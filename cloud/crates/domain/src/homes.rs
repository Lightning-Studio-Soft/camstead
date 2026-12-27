//! Homes (`contracts/homes.md`, ADR 0014 §4–§5, ADR 0028): hub links and
//! rejoin tokens, camera claims and join requests, encrypted backups,
//! settings sync, the alert history and the hub setup email. JSON is
//! camelCase; times carry milliseconds ([`crate::relay::millis`]).

use serde::{Deserialize, Serialize};

use crate::Timestamp;
use crate::auth::Jwks;
use crate::relay::millis;

// ---- §1 links ---------------------------------------------------------------

/// `POST /v1/homes/link-tickets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkTicket {
    pub ticket: String,
    #[serde(with = "millis")]
    pub expires_at: Timestamp,
}

/// `POST /v1/homes/link` (hub-signed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkRequest {
    pub ticket: String,
    pub public_key: String,
    pub name: String,
    pub cert_fingerprint: String,
    #[serde(default)]
    pub lan_addresses: Vec<String>,
}

/// `PUT /v1/homes/link` (hub-signed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkUpdate {
    pub name: String,
    pub cert_fingerprint: String,
    #[serde(default)]
    pub lan_addresses: Vec<String>,
    /// The accounts the hub knows (§1a): the cloud forgets its others.
    /// `None`: an older hub, which has none to tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub members: Option<Vec<String>>,
}

/// What a linked hub pins: the issuer and keys of rejoin tokens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkResponse {
    pub account_id: String,
    /// Masked (`s***@example.com`).
    pub email: String,
    pub issuer: String,
    pub keys: Jwks,
    #[serde(with = "millis")]
    pub linked_at: Timestamp,
}

fn yes() -> bool {
    true
}

/// A hub linked to the signed-in account, or one it's a member of (§1a).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Home {
    pub hub_id: String,
    pub name: String,
    pub public_key: String,
    pub cert_fingerprint: String,
    pub lan_addresses: Vec<String>,
    #[serde(with = "millis")]
    pub linked_at: Timestamp,
    #[serde(with = "millis")]
    pub updated_at: Timestamp,
    /// Linked to this account; false: a member of it.
    #[serde(default = "yes")]
    pub owner: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeList {
    pub homes: Vec<Home>,
}

// ---- §1a the other people of a home -------------------------------------------

/// `POST /v1/homes/member-tickets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberTicketRequest {
    pub hub_id: String,
}

/// `POST /v1/homes/members` (hub-signed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeMemberRequest {
    pub ticket: String,
}

/// Whose ticket it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeMember {
    pub account_id: String,
}

// ---- §2 rejoin --------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RejoinTokenRequest {
    /// The phone's new Ed25519 pairing key.
    pub public_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RejoinToken {
    pub token: String,
    #[serde(with = "millis")]
    pub expires_at: Timestamp,
}

// ---- §3 claims and join requests ---------------------------------------------

/// `POST /v1/homes/claims` (hub-signed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimRequest {
    /// The camera's salted hash (`contracts/homes.md` §3).
    pub camera: String,
    pub camera_name: String,
    /// The hub proved a factory reset (ADR 0028).
    #[serde(default)]
    pub reset: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClaimState {
    /// The hub's account holds it.
    Claimed,
    /// Nobody holds it, and the hub isn't linked.
    Unclaimed,
    /// Another account holds it; `ask` lets the person ask to join.
    Elsewhere,
    /// With `reset`: the claim moved (or was released).
    TakenOver,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimResult {
    pub state: ClaimState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<String>,
}

/// `POST /v1/me/join-requests`: about a camera another home claims (`ask`,
/// §3), or a whole home (`hub_id`, §2a). One of the two.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinRequestCreate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_id: Option<String>,
    /// The asker's X25519 key: the invite is sealed to it.
    pub public_key: String,
    pub device_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JoinState {
    Pending,
    Approved,
    Denied,
    Expired,
}

impl JoinState {
    pub fn as_str(self) -> &'static str {
        match self {
            JoinState::Pending => "pending",
            JoinState::Approved => "approved",
            JoinState::Denied => "denied",
            JoinState::Expired => "expired",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "pending" => JoinState::Pending,
            "approved" => JoinState::Approved,
            "denied" => JoinState::Denied,
            "expired" => JoinState::Expired,
            _ => return None,
        })
    }
}

fn is_false(b: &bool) -> bool {
    !b
}

/// A request to join a camera the signed-in account holds, or (`home`) one
/// of its homes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IncomingJoinRequest {
    pub id: String,
    pub state: JoinState,
    /// The owner's hub with the camera.
    pub hub_id: String,
    /// The owner's name for the camera; with `home`, the home's.
    pub camera_name: String,
    /// The asker's masked email.
    pub from: String,
    pub device_name: String,
    /// The whole home, not one camera (§2a).
    #[serde(default, skip_serializing_if = "is_false")]
    pub home: bool,
    /// With `home`: the asker's X25519 key, which the owner's app seals the
    /// invite to. (For a camera the owner's hub does, and reads it itself.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_key: Option<String>,
    #[serde(with = "millis")]
    pub created_at: Timestamp,
    #[serde(with = "millis")]
    pub expires_at: Timestamp,
}

/// A request the signed-in account made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutgoingJoinRequest {
    pub id: String,
    pub state: JoinState,
    /// The asker's name for the camera; with `home`, the home's.
    pub camera_name: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub home: bool,
    #[serde(with = "millis")]
    pub created_at: Timestamp,
    #[serde(with = "millis")]
    pub expires_at: Timestamp,
    /// The sealed `camstead://pair` invite, once approved.
    pub invite: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinRequests {
    pub incoming: Vec<IncomingJoinRequest>,
    pub outgoing: Vec<OutgoingJoinRequest>,
}

/// `GET /v1/homes/join-requests/{id}` (hub-signed): what the owner's hub
/// needs to make and seal the invite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubJoinRequest {
    pub id: String,
    /// The camera's hash.
    pub camera: String,
    /// The asker's X25519 key.
    pub public_key: String,
    pub device_name: String,
    pub state: JoinState,
}

/// `POST /v1/homes/join-requests/{id}/invite` (hub-signed), and
/// `POST /v1/me/join-requests/{id}/invite` (the owner, for a home).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinInviteUpload {
    pub invite: String,
}

// ---- §4 backups -------------------------------------------------------------

/// `PUT /v1/homes/backup` (hub-signed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupUpload {
    pub key_id: String,
    pub hub_name: String,
    pub cameras: u32,
    /// base64url of the sealed backup.
    pub sealed: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupMeta {
    pub hub_id: String,
    pub hub_name: String,
    pub key_id: String,
    pub cameras: u32,
    /// Size of the sealed backup.
    pub bytes: u64,
    #[serde(with = "millis")]
    pub uploaded_at: Timestamp,
    /// Null while the plan lasts; then 90 days after it was last seen paid.
    #[serde(with = "millis::option")]
    pub restorable_until: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupList {
    pub backups: Vec<BackupMeta>,
}

/// `GET /v1/me/backups/{hubId}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Backup {
    #[serde(flatten)]
    pub meta: BackupMeta,
    pub sealed: String,
}

// ---- §5 settings ------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedSettings {
    pub settings: Option<serde_json::Value>,
    pub revision: u64,
    #[serde(with = "millis::option")]
    pub updated_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingsPut {
    pub settings: serde_json::Value,
    /// The revision read; 0 for the first write.
    pub revision: u64,
}

// ---- §6 history -------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// The event id.
    pub id: String,
    #[serde(with = "millis")]
    pub at: Timestamp,
    /// base64url(nonce || ChaCha20-Poly1305 with the hub's history key).
    pub sealed: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryUpload {
    pub stream: String,
    pub entries: Vec<HistoryEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPage {
    pub entries: Vec<HistoryEntry>,
    #[serde(with = "millis::option")]
    pub next_before: Option<Timestamp>,
}

/// `POST /v1/homes/history`'s answer: how many days the owner's plan
/// keeps alerts (free 1, Plus 30).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryUploaded {
    pub days: u32,
}

// ---- §8 the hub setup email ------------------------------------------------

/// `POST /v1/me/hub-setup-email` (signed in): where the email went, masked
/// (`o***@example.com`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubSetupEmailSent {
    pub sent_to: String,
}

#[cfg(test)]
mod tests {
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use serde_json::Value;

    use super::*;

    fn round_trip<T: Serialize + DeserializeOwned>(name: &str, raw: &str) -> T {
        let parsed: T = serde_json::from_str(raw).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            serde_json::to_value(&parsed).unwrap(),
            serde_json::from_str::<Value>(raw).unwrap(),
            "round trip of {name}"
        );
        parsed
    }

    macro_rules! fixture {
        ($name:literal) => {
            include_str!(concat!("../../../../contracts/fixtures/homes/", $name))
        };
    }

    macro_rules! check {
        ($ty:ty, $name:literal) => {
            round_trip::<$ty>($name, fixture!($name))
        };
    }

    #[test]
    fn every_homes_fixture_round_trips() {
        check!(LinkTicket, "link_ticket.json");
        check!(LinkRequest, "link_request.json");
        let u = check!(LinkUpdate, "link_update.json");
        assert_eq!(u.members.unwrap().len(), 1);
        check!(MemberTicketRequest, "member_ticket_request.json");
        check!(HomeMemberRequest, "home_member_request.json");
        check!(HomeMember, "home_member.json");
        let r = check!(LinkResponse, "link_response.json");
        assert_eq!(r.keys.keys[0].kid, "k-2026-10");
        let homes = check!(HomeList, "home_list.json");
        assert_eq!((homes.homes.len(), homes.homes[0].owner), (1, true));
        let homes = check!(HomeList, "home_list_member.json");
        assert!(!homes.homes[0].owner);
        check!(RejoinTokenRequest, "rejoin_token_request.json");
        check!(RejoinToken, "rejoin_token.json");
        let c = check!(ClaimRequest, "claim_request.json");
        assert!(!c.reset);
        let r = check!(ClaimResult, "claim_result.json");
        assert_eq!((r.state, r.ask), (ClaimState::Claimed, None));
        let r = check!(ClaimResult, "claim_result_elsewhere.json");
        assert_eq!(r.state, ClaimState::Elsewhere);
        assert!(r.ask.is_some());
        check!(JoinRequestCreate, "join_request_create.json");
        let home = check!(JoinRequestCreate, "join_request_create_home.json");
        assert!(home.ask.is_none() && home.hub_id.is_some());
        let j = check!(JoinRequests, "join_requests_home.json");
        assert!(j.incoming[0].home && j.incoming[0].public_key.is_some());
        assert!(j.outgoing[0].home && !j.outgoing[1].home);
        let j = check!(JoinRequests, "join_requests.json");
        assert_eq!(j.incoming[0].state, JoinState::Pending);
        assert_eq!(j.outgoing[0].state, JoinState::Approved);
        assert_eq!(j.outgoing[1].invite, None);
        check!(HubJoinRequest, "join_request_hub.json");
        check!(JoinInviteUpload, "join_invite_upload.json");
        check!(BackupUpload, "backup_upload.json");
        let b = check!(BackupList, "backup_list.json");
        assert_eq!(b.backups[0].restorable_until, None);
        assert!(b.backups[1].restorable_until.is_some());
        let b = check!(Backup, "backup.json");
        assert_eq!(b.meta.cameras, 3);
        let s = check!(SyncedSettings, "settings.json");
        assert_eq!(s.revision, 3);
        check!(SettingsPut, "settings_put.json");
        let h = check!(HistoryUpload, "history_upload.json");
        assert_eq!(h.entries.len(), 1);
        let u = check!(HistoryUploaded, "history_uploaded.json");
        assert_eq!(u.days, 1);
        let p = check!(HistoryPage, "history_page.json");
        assert_eq!(p.next_before, None);
        let s = check!(HubSetupEmailSent, "hub_setup_email_sent.json");
        assert_eq!(s.sent_to, "o***@example.com");
    }

    /// The vectors' plain parts parse as the wire types they stand for.
    #[test]
    fn vectors_fit_the_wire_types() {
        let v: Value = serde_json::from_str(fixture!("history_vector.json")).unwrap();
        let entry: HistoryEntry = serde_json::from_value(v["entry"].clone()).unwrap();
        assert_eq!(entry.id, v["plaintext"]["event"]["id"]);
        let v: Value = serde_json::from_str(fixture!("backup_vector.json")).unwrap();
        assert_eq!(v["keyId"].as_str().unwrap().len(), 16);
        let v: Value = serde_json::from_str(fixture!("rejoin_vector.json")).unwrap();
        let _: Jwks = serde_json::from_value(v["keys"].clone()).unwrap();
        assert_eq!(
            v["claims"]["exp"].as_i64().unwrap() - v["claims"]["iat"].as_i64().unwrap(),
            300
        );
    }

    #[test]
    fn states_read_back() {
        for s in [
            JoinState::Pending,
            JoinState::Approved,
            JoinState::Denied,
            JoinState::Expired,
        ] {
            assert_eq!(JoinState::parse(s.as_str()), Some(s));
            assert_eq!(serde_json::to_value(s).unwrap(), s.as_str());
        }
        assert_eq!(
            serde_json::to_value(ClaimState::TakenOver).unwrap(),
            "takenOver"
        );
    }
}
