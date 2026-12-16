//! The camera's own rules (ADR 0042, `contracts/hub-api.md` → "The
//! camera's own rules"). Only their id, name and switch can be read, so
//! that's all the hub shows; a switch sends the camera's own reply back
//! with only `enable` changed, so what the hub can't read stays as it was.
//! Where the camera says so: `supportIfttt` (HTTPS abilities) or `linkages`
//! (Baichuan 199), as reolink_aio checks.
//!
//! Over Baichuan ("surveillance rules"): 685 lists their ids, 668 reads
//! one, 667 writes one back, ported from reolink_aio's `get_rule_ids`,
//! `get_rule` and `set_rule_enabled` (https://github.com/starkillerOG/reolink_aio,
//! MIT License, Copyright (c) 2021 starkillerOG; see NOTICE).

use camstead_core::camera_rules::{CameraRule, CameraRules};

use crate::baichuan::BaichuanClient;
use crate::baichuan::xml;
use crate::error::{Error, Result};

/// cmd 685: the ids of the camera's rules.
pub const LIST: u32 = 685;
/// cmd 668: one rule (its id in the body).
pub const GET: u32 = 668;
/// cmd 667: a rule written back (`IFTTTUpdate`).
pub const SET: u32 = 667;
/// cmd 199: the Baichuan abilities (`linkages`).
pub const ABILITIES: u32 = 199;
/// A camera keeps a handful; more would be a reply misread.
const MAX_RULES: usize = 64;

/// The body that asks 668 for rule `id` (reolink_aio's `GetRule`).
pub fn get_body(id: u32) -> String {
    format!(
        "{}<body>\n<IFTTTList version=\"1.1\">\n<id>{id}</id>\n</IFTTTList>\n</body>",
        xml::HEADER
    )
}

/// The ids in a 685 reply (every `id`, as reolink_aio reads it), in order,
/// without repeats.
pub fn parse_ids(reply: &str) -> Result<Vec<u32>> {
    let root = xml::parse(reply)?;
    let mut found = Vec::new();
    root.find_all("id", &mut found);
    let mut ids: Vec<u32> = Vec::new();
    for e in found {
        if let Ok(id) = e.text.trim().parse::<u32>()
            && !ids.contains(&id)
        {
            ids.push(id);
        }
    }
    ids.truncate(MAX_RULES);
    Ok(ids)
}

/// The rule in a 668 reply: `IFTTTList` → its first child (`linkage`)
/// with `id`, `enable` and `name`.
pub fn parse_rule(reply: &str) -> Result<Option<CameraRule>> {
    let root = xml::parse(reply)?;
    let list = if root.name == "IFTTTList" {
        Some(&root)
    } else {
        root.find("IFTTTList")
    };
    let Some(rule) = list.and_then(|l| l.children.first()) else {
        return Ok(None);
    };
    let Some(id) = rule.child("id").and_then(|e| e.text.trim().parse::<u32>().ok()) else {
        return Ok(None);
    };
    let enabled = rule
        .child("enable")
        .and_then(|e| e.text.trim().parse::<i64>().ok())
        .is_some_and(|v| v != 0);
    let name = rule.child("name").map(|e| e.text.trim().to_string()).unwrap_or_default();
    Ok(Some(CameraRule { id, name, enabled }))
}

/// A 668 reply made into the 667 body that switches it: `IFTTTList`
/// becomes `IFTTTUpdate` and its `linkage`'s `enable` is set, everything
/// else as the camera sent it. None when the reply has no `linkage/enable`.
pub fn switched(reply: &str, enabled: bool) -> Option<String> {
    let body = xml::with_child_text(reply, "linkage", "enable", if enabled { "1" } else { "0" })?;
    if !body.contains("<IFTTTList") {
        return None;
    }
    Some(body.replace("<IFTTTList", "<IFTTTUpdate").replace("</IFTTTList>", "</IFTTTUpdate>"))
}

/// Whether a 199 reply says `channel` has rules (`linkages` > 0 in its
/// item, or at the top for a camera on its own).
pub fn has_linkages(reply: &str, channel: u8) -> bool {
    let Ok(root) = xml::parse(reply) else { return false };
    let ver = |e: &xml::Element| e.int_of("linkages").is_some_and(|v| v > 0);
    let mut items = Vec::new();
    root.find_all("item", &mut items);
    let mine = items
        .iter()
        .find(|i| i.child("chnID").and_then(|c| c.text.trim().parse::<u8>().ok()) == Some(channel));
    match mine {
        Some(item) => ver(item),
        None => channel == 0 && ver(&root),
    }
}

/// Every rule the camera has, one request at a time.
pub async fn list(bc: &BaichuanClient, channel: u8) -> Result<CameraRules> {
    let reply = bc.request(LIST, Some(channel), "").await.map_err(unsupported)?;
    let mut rules = Vec::new();
    for id in parse_ids(&reply)? {
        let reply = bc.request(GET, Some(channel), &get_body(id)).await?;
        if let Some(rule) = parse_rule(&reply)? {
            rules.push(rule);
        }
    }
    Ok(CameraRules { rules })
}

/// Switch rule `id`, then read every rule back.
pub async fn set(bc: &BaichuanClient, channel: u8, id: u32, enabled: bool) -> Result<CameraRules> {
    let ids = parse_ids(&bc.request(LIST, Some(channel), "").await.map_err(unsupported)?)?;
    if !ids.contains(&id) {
        return Err(Error::Unsupported(format!("no rule {id}")));
    }
    let reply = bc.request(GET, Some(channel), &get_body(id)).await?;
    let body = switched(&reply, enabled).ok_or_else(|| Error::Protocol("the rule has no switch".into()))?;
    bc.request(SET, Some(channel), &body).await?;
    list(bc, channel).await
}

/// A camera that doesn't keep rules answers 685 with an error status.
fn unsupported(e: Error) -> Error {
    match e {
        Error::Status { .. } | Error::Protocol(_) | Error::Xml(_) => Error::Unsupported("camera rules".into()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" ?>\n<body>\n<IFTTTList version=\"1.1\">\n<linkage>\n<id>3</id>\n<enable>1</enable>\n<name>Porch light</name>\n<channel>0</channel>\n<trigger><type>people</type><schedule>ffffff</schedule></trigger>\n<action><whiteLed>1</whiteLed></action>\n</linkage>\n</IFTTTList>\n</body>\n";

    #[test]
    fn ids_names_and_switches() {
        let ids = "<?xml version=\"1.0\" ?><body><IFTTTIdList version=\"1.1\"><id>0</id><id>3</id><id>3</id></IFTTTIdList></body>";
        assert_eq!(parse_ids(ids).unwrap(), [0, 3]);
        assert_eq!(parse_ids("<body></body>").unwrap(), Vec::<u32>::new());
        assert_eq!(
            parse_rule(RULE).unwrap(),
            Some(CameraRule {
                id: 3,
                name: "Porch light".into(),
                enabled: true
            })
        );
        assert_eq!(parse_rule("<body><IFTTTList/></body>").unwrap(), None);
        assert!(get_body(7).contains("<IFTTTList version=\"1.1\">\n<id>7</id>"));
    }

    #[test]
    fn a_switch_changes_only_enable_and_the_list_name() {
        let off = switched(RULE, false).unwrap();
        assert_eq!(
            off,
            RULE.replace("<enable>1</enable>", "<enable>0</enable>")
                .replace("IFTTTList", "IFTTTUpdate")
        );
        // What the hub can't read stays byte for byte.
        assert!(off.contains("<trigger><type>people</type><schedule>ffffff</schedule></trigger>"));
        assert!(off.contains("<IFTTTUpdate version=\"1.1\">"));
        assert_eq!(
            switched("<body><IFTTTList><linkage><id>1</id></linkage></IFTTTList></body>", true),
            None
        );
    }

    #[test]
    fn linkages_by_channel() {
        let nvr = "<body><SupportList><item><chnID>0</chnID><linkages>0</linkages></item><item><chnID>1</chnID><linkages>1</linkages></item></SupportList></body>";
        assert!(!has_linkages(nvr, 0));
        assert!(has_linkages(nvr, 1));
        assert!(!has_linkages(nvr, 2));
        assert!(has_linkages("<body><Support><linkages>2</linkages></Support></body>", 0));
        assert!(!has_linkages("<body><Support><ptz>1</ptz></Support></body>", 0));
        assert!(!has_linkages("not xml <", 0));
    }
}
