//! The short tokens homes hands out, all EdDSA JWTs from the account
//! service's keys (`contracts/homes.md`):
//!
//! | `typ` | `aud` | Lasts | For |
//! |---|---|---|---|
//! | `link+jwt` | `camstead-link` | 10 min, once | the app → its hub → `POST /v1/homes/link` |
//! | `member+jwt` | `camstead-member` | 10 min, once | the app → its hub → `POST /v1/homes/members` |
//! | `rejoin+jwt` | `camstead-hub:<hubId>` | 5 min | the hub checks it with the keys it pinned |
//! | `ask+jwt` | `camstead-ask` | 1 h | "Ask to join" a claimed camera |

use camstead_platform::error::{ApiError, ErrorCode};
use camstead_platform::ids::random_token;
use camstead_platform::jwt::KeySet;
use serde::{Deserialize, Serialize};

pub const LINK_TYP: &str = "link+jwt";
pub const LINK_AUD: &str = "camstead-link";
pub const LINK_TTL_SECS: i64 = 600;

pub const MEMBER_TYP: &str = "member+jwt";
pub const MEMBER_AUD: &str = "camstead-member";

pub const REJOIN_TYP: &str = "rejoin+jwt";
pub const REJOIN_TTL_SECS: i64 = 300;

pub const ASK_TYP: &str = "ask+jwt";
pub const ASK_AUD: &str = "camstead-ask";
pub const ASK_TTL_SECS: i64 = 3600;

/// The audience of a rejoin token: the one hub it opens.
pub fn rejoin_aud(hub_id: &str) -> String {
    format!("camstead-hub:{hub_id}")
}

/// 128 random bits, base64url.
pub fn new_jti() -> String {
    random_token(16)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkClaims {
    pub iss: String,
    pub aud: String,
    /// The account.
    pub sub: String,
    pub iat: i64,
    pub exp: i64,
    pub jti: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberClaims {
    pub iss: String,
    pub aud: String,
    /// The account.
    pub sub: String,
    pub iat: i64,
    pub exp: i64,
    pub jti: String,
    /// The one hub that may use it.
    pub hub: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RejoinClaims {
    pub iss: String,
    pub aud: String,
    /// The owner account, or a member's.
    pub sub: String,
    pub iat: i64,
    pub exp: i64,
    pub jti: String,
    /// The phone's new Ed25519 pairing key.
    pub dpk: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskClaims {
    pub iss: String,
    pub aud: String,
    /// The camera's hash.
    pub sub: String,
    pub iat: i64,
    pub exp: i64,
    pub jti: String,
    /// The asking hub.
    pub hub: String,
    /// Its name for the camera.
    pub cam: String,
}

pub fn link_ticket(keys: &KeySet, account: &str, now: i64) -> Result<(String, i64), ApiError> {
    let exp = now + LINK_TTL_SECS;
    let claims = LinkClaims {
        iss: keys.settings().issuer.clone(),
        aud: LINK_AUD.into(),
        sub: account.into(),
        iat: now,
        exp,
        jti: new_jti(),
    };
    Ok((keys.sign(LINK_TYP, &claims)?, exp))
}

/// A link ticket's claims, or `400 invalid_token`.
pub fn read_link_ticket(keys: &KeySet, ticket: &str, now: i64) -> Result<LinkClaims, ApiError> {
    keys.verify::<LinkClaims>(ticket, LINK_TYP, LINK_AUD, now)
        .ok()
        .filter(|c| c.exp >= now)
        .ok_or_else(|| ApiError::with_message(ErrorCode::InvalidToken, "Invalid or expired ticket"))
}

pub fn member_ticket(
    keys: &KeySet,
    account: &str,
    hub_id: &str,
    now: i64,
) -> Result<(String, i64), ApiError> {
    let exp = now + LINK_TTL_SECS;
    let claims = MemberClaims {
        iss: keys.settings().issuer.clone(),
        aud: MEMBER_AUD.into(),
        sub: account.into(),
        iat: now,
        exp,
        jti: new_jti(),
        hub: hub_id.into(),
    };
    Ok((keys.sign(MEMBER_TYP, &claims)?, exp))
}

/// A member ticket's claims, or `400 invalid_token` (another hub's too).
pub fn read_member_ticket(
    keys: &KeySet,
    ticket: &str,
    hub_id: &str,
    now: i64,
) -> Result<MemberClaims, ApiError> {
    keys.verify::<MemberClaims>(ticket, MEMBER_TYP, MEMBER_AUD, now)
        .ok()
        .filter(|c| c.exp >= now && c.hub == hub_id)
        .ok_or_else(|| ApiError::with_message(ErrorCode::InvalidToken, "Invalid or expired ticket"))
}

pub fn rejoin_token(
    keys: &KeySet,
    hub_id: &str,
    account: &str,
    device_key: &str,
    now: i64,
) -> Result<(String, RejoinClaims), ApiError> {
    let claims = RejoinClaims {
        iss: keys.settings().issuer.clone(),
        aud: rejoin_aud(hub_id),
        sub: account.into(),
        iat: now,
        exp: now + REJOIN_TTL_SECS,
        jti: new_jti(),
        dpk: device_key.into(),
    };
    Ok((keys.sign(REJOIN_TYP, &claims)?, claims))
}

pub fn ask_ticket(
    keys: &KeySet,
    camera: &str,
    hub_id: &str,
    camera_name: &str,
    now: i64,
) -> Result<String, ApiError> {
    keys.sign(
        ASK_TYP,
        &AskClaims {
            iss: keys.settings().issuer.clone(),
            aud: ASK_AUD.into(),
            sub: camera.into(),
            iat: now,
            exp: now + ASK_TTL_SECS,
            jti: new_jti(),
            hub: hub_id.into(),
            cam: camera_name.into(),
        },
    )
}

/// An ask ticket's claims, or `400 invalid_token`.
pub fn read_ask_ticket(keys: &KeySet, ask: &str, now: i64) -> Result<AskClaims, ApiError> {
    keys.verify::<AskClaims>(ask, ASK_TYP, ASK_AUD, now)
        .ok()
        .filter(|c| c.exp >= now)
        .ok_or_else(|| ApiError::with_message(ErrorCode::InvalidToken, "Invalid or expired ask"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_791_820_800;

    #[test]
    fn tickets_are_bound_to_their_use() {
        let keys = KeySet::generate_dev().unwrap();
        let (ticket, exp) = link_ticket(&keys, "acct", NOW).unwrap();
        assert_eq!(exp, NOW + 600);
        let c = read_link_ticket(&keys, &ticket, NOW + 10).unwrap();
        assert_eq!((c.sub.as_str(), c.jti.len()), ("acct", 22));
        assert!(
            read_link_ticket(&keys, &ticket, NOW + 601).is_err(),
            "expired"
        );

        let ask = ask_ticket(&keys, "cam-hash", "hub", "Porch", NOW).unwrap();
        let c = read_ask_ticket(&keys, &ask, NOW).unwrap();
        assert_eq!(
            (c.sub.as_str(), c.hub.as_str(), c.cam.as_str()),
            ("cam-hash", "hub", "Porch")
        );
        // One kind never passes as another.
        assert!(read_link_ticket(&keys, &ask, NOW).is_err());
        assert!(read_ask_ticket(&keys, &ticket, NOW).is_err());
        let (member, exp) = member_ticket(&keys, "acct", "hub-1", NOW).unwrap();
        assert_eq!(exp, NOW + 600);
        let c = read_member_ticket(&keys, &member, "hub-1", NOW).unwrap();
        assert_eq!((c.sub.as_str(), c.hub.as_str()), ("acct", "hub-1"));
        assert!(read_member_ticket(&keys, &member, "hub-2", NOW).is_err());
        assert!(read_member_ticket(&keys, &member, "hub-1", NOW + 601).is_err());
        // A member's ticket never links the hub, nor the other way round.
        assert!(read_link_ticket(&keys, &member, NOW).is_err());
        assert!(read_member_ticket(&keys, &ticket, "hub-1", NOW).is_err());
        // An access token isn't a ticket.
        let access = keys
            .sign(
                camstead_platform::jwt::ACCESS_TYP,
                &serde_json::json!({ "iss": keys.settings().issuer, "aud": LINK_AUD, "sub": "acct", "exp": NOW + 60 }),
            )
            .unwrap();
        assert!(read_link_ticket(&keys, &access, NOW).is_err());
        // Another cloud's keys.
        let other = KeySet::generate_dev().unwrap();
        assert!(read_link_ticket(&other, &ticket, NOW).is_err());
    }

    /// Shaped like `contracts/fixtures/homes/rejoin_vector.json`: what the
    /// hub checks.
    #[test]
    fn rejoin_tokens_carry_what_the_hub_checks() {
        let keys = KeySet::generate_dev().unwrap();
        let (token, claims) = rejoin_token(&keys, "hub-1", "acct", "dpk", NOW).unwrap();
        assert_eq!(claims.aud, "camstead-hub:hub-1");
        assert_eq!(claims.exp - claims.iat, 300);
        let back: RejoinClaims = keys
            .verify(&token, REJOIN_TYP, "camstead-hub:hub-1", NOW)
            .unwrap();
        assert_eq!(back, claims);
        assert!(
            keys.verify::<RejoinClaims>(&token, REJOIN_TYP, "camstead-hub:hub-2", NOW)
                .is_err(),
            "another hub"
        );
        let vector: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../contracts/fixtures/homes/rejoin_vector.json"
        ))
        .unwrap();
        let fixture: RejoinClaims = serde_json::from_value(vector["claims"].clone()).unwrap();
        let mut ours = serde_json::to_value(&claims)
            .unwrap()
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        let mut theirs = vector["claims"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        ours.sort();
        theirs.sort();
        assert_eq!(ours, theirs, "the same claims as the vector");
        assert_eq!(fixture.exp - fixture.iat, REJOIN_TTL_SECS);
        // The vector's header names the same typ.
        let header = vector["token"].as_str().unwrap().split('.').next().unwrap();
        let header = camstead_platform::ed25519::decode_b64url(header).unwrap();
        let header: serde_json::Value = serde_json::from_slice(&header).unwrap();
        assert_eq!(header["typ"], REJOIN_TYP);
        assert_eq!(header["alg"], "EdDSA");
    }
}
