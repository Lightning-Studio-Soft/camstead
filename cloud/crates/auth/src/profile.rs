//! Users and identities in the identity table.
//!
//! | pk | sk | |
//! |---|---|---|
//! | `USER#<uid>` | `PROFILE` | kind, email, providers, idps, displayName, createdAt, deleted, termsAccepted, termsAcceptedAt |
//! | `IDP#<provider>#<subject>` | `IDP` | uid (+ secretHash for guests); unique by conditional put |

use aws_sdk_dynamodb::types::{Put, TransactWriteItem, Update};
use camstead_aws::ddb::{self, Item};
use camstead_domain::auth::{Provider, TERMS_VERSION, Terms, User, UserKind};
use camstead_platform::error::ApiError;
use chrono::{DateTime, Utc};

use crate::state::AuthState;

pub fn user_pk(uid: &str) -> String {
    format!("USER#{uid}")
}

pub const PROFILE_SK: &str = "PROFILE";

/// An identity's key part after `IDP#`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdentityKey {
    Guest(String),
    Apple(String),
    Google(String),
    /// SHA-256 of the normalized address.
    Email(String),
}

impl IdentityKey {
    pub fn pk(&self) -> String {
        format!("IDP#{}", self.tag())
    }

    /// `apple#<sub>` etc.; stored on the profile so a purge can find them.
    pub fn tag(&self) -> String {
        match self {
            IdentityKey::Guest(s) => format!("guest#{s}"),
            IdentityKey::Apple(s) => format!("apple#{s}"),
            IdentityKey::Google(s) => format!("google#{s}"),
            IdentityKey::Email(s) => format!("email#{s}"),
        }
    }

    pub fn provider(&self) -> Option<Provider> {
        match self {
            IdentityKey::Guest(_) => None,
            IdentityKey::Apple(_) => Some(Provider::Apple),
            IdentityKey::Google(_) => Some(Provider::Google),
            IdentityKey::Email(_) => Some(Provider::Email),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub id: String,
    pub kind: UserKind,
    pub email: Option<String>,
    pub providers: Vec<Provider>,
    pub idps: Vec<String>,
    pub display_name: Option<String>,
    pub created_at: DateTime<Utc>,
    pub deleted: bool,
    pub apple_refresh_token: Option<String>,
    /// The Services ID that token was issued to (the browser, ADR 0111);
    /// `None`: the bundle id (native sign-in).
    pub apple_refresh_client: Option<String>,
    /// The terms version this account accepted, and when (first time).
    pub terms_accepted: Option<String>,
    pub terms_accepted_at: Option<DateTime<Utc>>,
}

fn provider_str(p: Provider) -> &'static str {
    match p {
        Provider::Apple => "apple",
        Provider::Google => "google",
        Provider::Email => "email",
    }
}

fn parse_provider(s: &str) -> Option<Provider> {
    match s {
        "apple" => Some(Provider::Apple),
        "google" => Some(Provider::Google),
        "email" => Some(Provider::Email),
        _ => None,
    }
}

impl Profile {
    pub fn to_user(&self) -> User {
        User {
            id: self.id.clone(),
            kind: self.kind,
            email: self.email.clone(),
            providers: self.providers.clone(),
            display_name: self.display_name.clone(),
            created_at: self.created_at,
            terms: Some(Terms {
                current: TERMS_VERSION.to_string(),
                accepted: self.terms_accepted.clone(),
                accepted_at: self.terms_accepted_at,
            }),
        }
    }

    pub fn from_item(item: &Item) -> Result<Self, ApiError> {
        let created: String = ddb::req_s(item, "createdAt")?;
        Ok(Self {
            id: ddb::req_s(item, "id")?,
            kind: if ddb::get_s(item, "kind") == Some("member") {
                UserKind::Member
            } else {
                UserKind::Guest
            },
            email: ddb::get_s(item, "email").map(str::to_string),
            providers: ddb::get_list_s(item, "providers")
                .iter()
                .filter_map(|p| parse_provider(p))
                .collect(),
            idps: ddb::get_list_s(item, "idps"),
            display_name: ddb::get_s(item, "displayName").map(str::to_string),
            created_at: DateTime::parse_from_rfc3339(&created)
                .map_err(ApiError::internal)?
                .with_timezone(&Utc),
            deleted: ddb::get_bool(item, "deleted"),
            apple_refresh_token: ddb::get_s(item, "appleRefreshToken").map(str::to_string),
            apple_refresh_client: ddb::get_s(item, "appleRefreshClient").map(str::to_string),
            terms_accepted: ddb::get_s(item, "termsAccepted").map(str::to_string),
            terms_accepted_at: ddb::get_s(item, "termsAcceptedAt")
                .and_then(|t| DateTime::parse_from_rfc3339(t).ok())
                .map(|t| t.with_timezone(&Utc)),
        })
    }

    pub fn to_item(&self) -> Item {
        let mut item = ddb::key(user_pk(&self.id), PROFILE_SK);
        item.insert("id".into(), ddb::s(&self.id));
        item.insert(
            "kind".into(),
            ddb::s(if self.kind == UserKind::Member {
                "member"
            } else {
                "guest"
            }),
        );
        if let Some(e) = &self.email {
            item.insert("email".into(), ddb::s(e));
        }
        let providers: Vec<String> = self
            .providers
            .iter()
            .map(|p| provider_str(*p).to_string())
            .collect();
        item.insert("providers".into(), ddb::ss(&providers));
        item.insert("idps".into(), ddb::ss(&self.idps));
        if let Some(n) = &self.display_name {
            item.insert("displayName".into(), ddb::s(n));
        }
        item.insert(
            "createdAt".into(),
            ddb::s(camstead_platform::clock::rfc3339(self.created_at)),
        );
        item.insert("deleted".into(), ddb::b(self.deleted));
        if let Some(t) = &self.apple_refresh_token {
            item.insert("appleRefreshToken".into(), ddb::s(t));
            if let Some(c) = &self.apple_refresh_client {
                item.insert("appleRefreshClient".into(), ddb::s(c));
            }
        }
        if let (Some(v), Some(at)) = (&self.terms_accepted, self.terms_accepted_at) {
            item.insert("termsAccepted".into(), ddb::s(v));
            item.insert(
                "termsAcceptedAt".into(),
                ddb::s(camstead_platform::clock::rfc3339(at)),
            );
        }
        item
    }
}

pub async fn get_profile(state: &AuthState, uid: &str) -> Result<Option<Profile>, ApiError> {
    let out = state
        .ddb
        .get_item()
        .table_name(&state.tables.identity)
        .set_key(Some(ddb::key(user_pk(uid), PROFILE_SK)))
        .consistent_read(true)
        .send()
        .await
        .map_err(ddb::sdk_err("get profile"))?;
    out.item.as_ref().map(Profile::from_item).transpose()
}

/// A live (not deleted) profile or `401` (the account is gone).
pub async fn require_profile(state: &AuthState, uid: &str) -> Result<Profile, ApiError> {
    match get_profile(state, uid).await? {
        Some(p) if !p.deleted => Ok(p),
        _ => Err(ApiError::new(camstead_platform::ErrorCode::SessionRevoked)),
    }
}

pub async fn put_profile(state: &AuthState, profile: &Profile) -> Result<(), ApiError> {
    state
        .ddb
        .put_item()
        .table_name(&state.tables.identity)
        .set_item(Some(profile.to_item()))
        .send()
        .await
        .map_err(ddb::sdk_err("put profile"))?;
    Ok(())
}

/// An identity row.
#[derive(Debug, Clone)]
pub struct IdentityRow {
    pub uid: String,
    pub secret_hash: Option<String>,
}

pub async fn get_identity(
    state: &AuthState,
    key: &IdentityKey,
) -> Result<Option<IdentityRow>, ApiError> {
    let out = state
        .ddb
        .get_item()
        .table_name(&state.tables.identity)
        .set_key(Some(ddb::key(key.pk(), "IDP")))
        .consistent_read(true)
        .send()
        .await
        .map_err(ddb::sdk_err("get identity"))?;
    Ok(out.item.map(|item| IdentityRow {
        uid: ddb::get_s(&item, "uid").unwrap_or_default().to_string(),
        secret_hash: ddb::get_s(&item, "secretHash").map(str::to_string),
    }))
}

fn identity_put(
    state: &AuthState,
    key: &IdentityKey,
    uid: &str,
    secret_hash: Option<&str>,
) -> Result<TransactWriteItem, ApiError> {
    let mut item = ddb::key(key.pk(), "IDP");
    item.insert("uid".into(), ddb::s(uid));
    if let Some(h) = secret_hash {
        item.insert("secretHash".into(), ddb::s(h));
    }
    let put = Put::builder()
        .table_name(&state.tables.identity)
        .set_item(Some(item))
        .condition_expression("attribute_not_exists(pk)")
        .build()
        .map_err(ApiError::internal)?;
    Ok(TransactWriteItem::builder().put(put).build())
}

/// Creates a user and its first identity atomically. `Ok(false)` if the
/// identity was taken concurrently (caller re-reads it).
pub async fn create_user(
    state: &AuthState,
    profile: &Profile,
    key: &IdentityKey,
    secret_hash: Option<&str>,
) -> Result<bool, ApiError> {
    let profile_put = Put::builder()
        .table_name(&state.tables.identity)
        .set_item(Some(profile.to_item()))
        .condition_expression("attribute_not_exists(pk)")
        .build()
        .map_err(ApiError::internal)?;
    let result = state
        .ddb
        .transact_write_items()
        .transact_items(TransactWriteItem::builder().put(profile_put).build())
        .transact_items(identity_put(state, key, &profile.id, secret_hash)?)
        .send()
        .await;
    match result {
        Ok(_) => Ok(true),
        Err(e) if ddb::cancellation_reasons(&e).is_some() => Ok(false),
        Err(e) => Err(ApiError::internal(format!("create user: {e:?}"))),
    }
}

/// Attaches an identity to an existing user (and makes them a member).
/// `Ok(false)` if the identity was taken concurrently.
pub async fn link_identity(
    state: &AuthState,
    profile: &Profile,
    key: &IdentityKey,
    email: Option<&str>,
) -> Result<bool, ApiError> {
    let mut providers: Vec<String> = profile
        .providers
        .iter()
        .map(|p| provider_str(*p).to_string())
        .collect();
    if let Some(p) = key.provider() {
        let s = provider_str(p).to_string();
        if !providers.contains(&s) {
            providers.push(s);
        }
    }
    let mut idps = profile.idps.clone();
    if !idps.contains(&key.tag()) {
        idps.push(key.tag());
    }
    let mut update = Update::builder()
        .table_name(&state.tables.identity)
        .set_key(Some(ddb::key(user_pk(&profile.id), PROFILE_SK)))
        .condition_expression("attribute_exists(pk) AND deleted = :f")
        .expression_attribute_values(":f", ddb::b(false))
        .expression_attribute_values(":member", ddb::s("member"))
        .expression_attribute_values(":providers", ddb::ss(&providers))
        .expression_attribute_values(":idps", ddb::ss(&idps))
        .expression_attribute_names("#kind", "kind");
    let mut expr = "SET #kind = :member, providers = :providers, idps = :idps".to_string();
    if let Some(e) = email.filter(|_| profile.email.is_none()) {
        expr.push_str(", email = :email");
        update = update.expression_attribute_values(":email", ddb::s(e));
    }
    let update = update
        .update_expression(expr)
        .build()
        .map_err(ApiError::internal)?;
    let result = state
        .ddb
        .transact_write_items()
        .transact_items(TransactWriteItem::builder().update(update).build())
        .transact_items(identity_put(state, key, &profile.id, None)?)
        .send()
        .await;
    match result {
        Ok(_) => Ok(true),
        Err(e) if ddb::cancellation_reasons(&e).is_some() => Ok(false),
        Err(e) => Err(ApiError::internal(format!("link identity: {e:?}"))),
    }
}

/// Removes identity rows (deletion, merge) so they can sign up afresh.
pub async fn delete_identities(state: &AuthState, tags: &[String]) -> Result<(), ApiError> {
    for tag in tags {
        state
            .ddb
            .delete_item()
            .table_name(&state.tables.identity)
            .set_key(Some(ddb::key(format!("IDP#{tag}"), "IDP")))
            .send()
            .await
            .map_err(ddb::sdk_err("delete identity"))?;
    }
    Ok(())
}

/// Records `version` as accepted at `at`, unless the account already
/// accepted that version (the first `acceptedAt` stays, also when two
/// requests race). Returns the profile as stored.
pub async fn accept_terms(
    state: &AuthState,
    profile: &Profile,
    version: &str,
    at: DateTime<Utc>,
) -> Result<Profile, ApiError> {
    let result = state
        .ddb
        .update_item()
        .table_name(&state.tables.identity)
        .set_key(Some(ddb::key(user_pk(&profile.id), PROFILE_SK)))
        .condition_expression(
            "attribute_exists(pk) AND deleted = :f \
             AND (attribute_not_exists(termsAccepted) OR termsAccepted <> :v)",
        )
        .update_expression("SET termsAccepted = :v, termsAcceptedAt = :at")
        .expression_attribute_values(":f", ddb::b(false))
        .expression_attribute_values(":v", ddb::s(version))
        .expression_attribute_values(":at", ddb::s(camstead_platform::clock::rfc3339(at)))
        .send()
        .await;
    match result {
        Ok(_) => {}
        // Already accepted by a concurrent request, or the account is gone.
        Err(e) if ddb::is_conditional_failure(&e) => {}
        Err(e) => return Err(ddb::sdk_err("accept terms")(e)),
    }
    require_profile(state, &profile.id).await
}
