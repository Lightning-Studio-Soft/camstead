//! An event reaches the alert stream only when its linkage has "Notify
//! Surveillance Center" (`notificationMethod` `center`) in
//! `/ISAPI/Event/triggers` (pyHik, Home Assistant's docs). When the owner
//! adds a camera, the hub adds `center` to the triggers of the events it
//! maps (motion, line crossing, intrusion, region entrance and exit,
//! tampering, PIR, faces) on that channel, and leaves every other linkage
//! as it was. Whether each detection is switched on stays the owner's.

use crate::events::Alert;
use crate::xml::{self, Edits};

/// The channel a trigger is for (pyHik's `CHANNEL_NAMES` order).
fn channel_of(trigger: roxmltree::Node<'_, '_>) -> u32 {
    ["dynVideoInputChannelID", "videoInputChannelID", "dynInputIOPortID", "inputIOPortID"]
        .iter()
        .find_map(|n| xml::child_u32(trigger, n))
        .unwrap_or(1)
}

/// Each trigger of `channel` the hub maps that doesn't notify the center
/// yet: its id and the `EventTrigger` document to `PUT` at
/// `/ISAPI/Event/triggers/{id}`.
pub fn missing_center(text: &str, channel: u32) -> Vec<(String, String)> {
    let Ok(doc) = xml::parse(text.trim()) else { return Vec::new() };
    let src = text.trim();
    xml::find_all(doc.root_element(), "EventTrigger")
        .filter_map(|t| {
            let id = xml::child_text(t, "id")?.to_string();
            let event_type = xml::child_text(t, "eventType")?.to_string();
            let alert = Alert {
                event_type,
                active: true,
                channel: None,
                target: None,
            };
            if alert.detection().is_none() || channel_of(t) != channel {
                return None;
            }
            let has_center =
                xml::find_all(t, "notificationMethod").any(|m| xml::own_text(m).is_some_and(|v| v.eq_ignore_ascii_case("center")));
            if has_center {
                return None;
            }
            Some((id, with_center(src, t)?))
        })
        .collect()
}

/// The trigger alone, as a document, with `center` added to its
/// notifications.
fn with_center(src: &str, trigger: roxmltree::Node<'_, '_>) -> Option<String> {
    const CENTER: &str = "<EventTriggerNotification><id>center</id><notificationMethod>center</notificationMethod><notificationRecurrence>beginning</notificationRecurrence></EventTriggerNotification>";
    let range = trigger.range();
    let own = &src[range.clone()];
    let doc = xml::parse(own).ok()?;
    let root = doc.root_element();
    let mut edits = Edits::new();
    match xml::child(root, "EventTriggerNotificationList") {
        Some(list) => edits.append_child(own, list, CENTER),
        None => edits.append_child(
            own,
            root,
            &format!("<EventTriggerNotificationList>{CENTER}</EventTriggerNotificationList>"),
        ),
    }
    let mut out = edits.apply(own);
    // Cut out of its list, it may have lost the namespace it inherited.
    let start_tag = out.split_once('>').map(|(s, _)| s.to_string())?;
    if !start_tag.contains("xmlns") {
        let ns = trigger.tag_name().namespace().unwrap_or(xml::NS);
        out = out.replacen(&start_tag, &format!("{start_tag} version=\"2.0\" xmlns=\"{ns}\""), 1);
    }
    Some(format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>{out}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRIGGERS: &str = include_str!("../tests/fixtures/event_triggers.xml");

    #[test]
    fn center_is_added_where_it_is_missing() {
        let missing = missing_center(TRIGGERS, 1);
        let ids: Vec<&str> = missing.iter().map(|(id, _)| id.as_str()).collect();
        // VMD already notifies the center; video loss isn't an event the
        // hub maps; channel 2's line crossing is another camera's.
        assert_eq!(ids, ["fielddetection-1", "linedetection-1"]);
        let (_, body) = &missing[0];
        let doc = xml::parse(body).unwrap();
        let root = doc.root_element();
        assert_eq!(root.tag_name().namespace(), Some("http://www.isapi.org/ver20/XMLSchema"));
        let methods: Vec<&str> = xml::find_all(root, "notificationMethod").filter_map(xml::own_text).collect();
        assert_eq!(methods, ["record", "center"], "the record linkage stays");
        // A trigger without a list gets one.
        let (_, line) = &missing[1];
        assert!(line.contains("<EventTriggerNotificationList><EventTriggerNotification><id>center</id>"));
        assert!(missing_center(TRIGGERS, 3).is_empty());
    }
}
