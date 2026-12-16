//! Pushes the hub uses: alarms (cmd 33, motion and AI detections per channel)
//! and privacy mode (cmd 623).
//!
//! Field meanings follow reolink_aio (MIT, see NOTICE) `baichuan.py::_parse_xml`.

use std::collections::BTreeSet;

use camstead_core::api::Detection;

use super::xml::Element;

/// The detections active on one channel at the moment of the push.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlarmState {
    pub channel: u8,
    pub active: BTreeSet<Detection>,
}

/// Parse an `<AlarmEventList>` push. Each entry is the full current state of
/// its channel (an empty set means everything ended).
pub fn parse_alarm_list(root: &Element) -> Vec<AlarmState> {
    let mut entries = Vec::new();
    root.find_all("AlarmEvent", &mut entries);
    entries
        .into_iter()
        .filter_map(|ev| {
            let channel = u8::try_from(ev.int_of("channelId")?).ok()?;
            let mut active = BTreeSet::new();
            if let Some(status) = ev.text_of("status") {
                for token in status.split(',').map(str::trim) {
                    match token {
                        "MD" => {
                            active.insert(Detection::Motion);
                        }
                        "visitor" => {
                            active.insert(Detection::Visitor);
                        }
                        _ => {}
                    }
                }
            }
            if let Some(ai) = ev.text_of("AItype") {
                for token in ai.split(',').map(str::trim) {
                    let d = match token {
                        "people" | "face" => Some(Detection::Person),
                        "vehicle" => Some(Detection::Vehicle),
                        "dog_cat" => Some(Detection::Pet),
                        "cry" => Some(Detection::Cry),
                        "other" => Some(Detection::Motion),
                        _ => None,
                    };
                    if let Some(d) = d {
                        active.insert(d);
                    }
                }
            }
            Some(AlarmState { channel, active })
        })
        .collect()
}

/// Privacy mode of one channel (`sleep` = privacy on).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrivacyState {
    pub channel: u8,
    pub on: bool,
}

/// Parse a privacy push (cmd 623): one `<status>` per channel, or a bare
/// `<sleep>` for channel 0. Field meanings follow reolink_aio's cmd 623 handler.
pub fn parse_privacy_list(root: &Element) -> Vec<PrivacyState> {
    let mut entries = Vec::new();
    root.find_all("status", &mut entries);
    if entries.is_empty() {
        entries.push(root);
    }
    entries
        .into_iter()
        .filter_map(|item| {
            let channel = item.int_of("channelId").map_or(Some(0), |c| u8::try_from(c).ok())?;
            let on = item.int_of("sleep")? != 0;
            Some(PrivacyState { channel, on })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::xml;
    use super::*;

    #[test]
    fn privacy_push_per_channel() {
        let root = xml::parse(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" ?><body><sleepStatusList version=\"1.1\"><status><channelId>0</channelId><sleep>1</sleep></status><status><channelId>1</channelId><sleep>0</sleep></status></sleepStatusList></body>",
        )
        .unwrap();
        assert_eq!(
            parse_privacy_list(&root),
            vec![PrivacyState { channel: 0, on: true }, PrivacyState { channel: 1, on: false }]
        );
    }

    #[test]
    fn privacy_push_without_channel_is_channel_zero() {
        let root =
            xml::parse("<?xml version=\"1.0\" encoding=\"UTF-8\" ?><body><sleepState version=\"1.1\"><sleep>0</sleep></sleepState></body>")
                .unwrap();
        assert_eq!(parse_privacy_list(&root), vec![PrivacyState { channel: 0, on: false }]);
        let none = xml::parse("<?xml version=\"1.0\" encoding=\"UTF-8\" ?><body><other>1</other></body>").unwrap();
        assert!(parse_privacy_list(&none).is_empty());
    }

    fn list(status: &str, ai: &str) -> Element {
        xml::parse(&format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" ?><body><AlarmEventList version=\"1.1\"><AlarmEvent version=\"1.1\"><channelId>0</channelId><status>{status}</status><recording>0</recording><timeStamp>0</timeStamp><AItype>{ai}</AItype></AlarmEvent></AlarmEventList></body>"
        ))
        .unwrap()
    }

    #[test]
    fn person_without_motion_flag() {
        // What an E1 Pro sends when a person walks past.
        let s = parse_alarm_list(&list("none", "people"));
        assert_eq!(
            s,
            vec![AlarmState {
                channel: 0,
                active: [Detection::Person].into()
            }]
        );
    }

    #[test]
    fn motion_and_pet() {
        let s = parse_alarm_list(&list("MD", "dog_cat"));
        assert_eq!(s[0].active, [Detection::Motion, Detection::Pet].into());
    }

    #[test]
    fn all_clear() {
        let s = parse_alarm_list(&list("none", "none"));
        assert!(s[0].active.is_empty());
    }
}
