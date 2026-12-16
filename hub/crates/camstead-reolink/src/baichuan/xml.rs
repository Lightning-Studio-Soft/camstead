//! A tiny XML tree for Baichuan bodies (they're small and flat), plus the
//! request templates.

use quick_xml::Reader;
use quick_xml::events::Event;

pub const HEADER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" ?>\n";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Element {
    pub name: String,
    pub text: String,
    pub children: Vec<Element>,
}

impl Element {
    /// First descendant (depth-first) with this tag name.
    pub fn find(&self, name: &str) -> Option<&Element> {
        self.children
            .iter()
            .find_map(|c| if c.name == name { Some(c) } else { c.find(name) })
    }

    /// Every descendant with this tag name.
    pub fn find_all<'a>(&'a self, name: &str, out: &mut Vec<&'a Element>) {
        for c in &self.children {
            if c.name == name {
                out.push(c);
            }
            c.find_all(name, out);
        }
    }

    pub fn text_of(&self, name: &str) -> Option<&str> {
        self.find(name).map(|e| e.text.trim())
    }

    pub fn int_of(&self, name: &str) -> Option<i64> {
        self.text_of(name).and_then(|t| t.parse().ok())
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }
}

#[derive(Debug, thiserror::Error)]
#[error("bad XML from camera: {0}")]
pub struct XmlError(String);

/// Parse a document into its root element.
pub fn parse(xml: &str) -> Result<Element, XmlError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<Element> = vec![Element {
        name: "#document".into(),
        ..Default::default()
    }];
    loop {
        match reader.read_event().map_err(|e| XmlError(e.to_string()))? {
            Event::Start(e) => {
                let name = AsRef::<str>::as_ref(&e.name()).to_string();
                stack.push(Element {
                    name,
                    ..Default::default()
                });
            }
            Event::Empty(e) => {
                let name = AsRef::<str>::as_ref(&e.name()).to_string();
                let el = Element {
                    name,
                    ..Default::default()
                };
                stack.last_mut().expect("stack never empty").children.push(el);
            }
            Event::Text(t) => {
                let text = t.xml10_content();
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&text);
                }
            }
            Event::GeneralRef(r) => {
                // Entities like &amp; inside text.
                let name: String = AsRef::<str>::as_ref(&r).to_string();
                let ch = match name.as_str() {
                    "amp" => "&",
                    "lt" => "<",
                    "gt" => ">",
                    "quot" => "\"",
                    "apos" => "'",
                    _ => "",
                };
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(ch);
                }
            }
            Event::End(_) => {
                let el = stack.pop().ok_or_else(|| XmlError("unbalanced end tag".into()))?;
                stack
                    .last_mut()
                    .ok_or_else(|| XmlError("unbalanced end tag".into()))?
                    .children
                    .push(el);
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let mut doc = stack.into_iter().next().ok_or_else(|| XmlError("empty document".into()))?;
    if doc.children.len() == 1 {
        Ok(doc.children.remove(0))
    } else {
        Ok(doc)
    }
}

/// `xml` with the text of `parent`'s direct child `child` (the first) set
/// to `value`, everything else byte for byte as it was (attributes,
/// elements the hub doesn't know): for a read-modify-write of a camera's
/// own reply. `None` when there's no such child.
pub fn with_child_text(xml: &str, parent: &str, child: &str, value: &str) -> Option<String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<String> = vec![];
    let mut open: Option<(usize, usize)> = None;
    loop {
        let before = usize::try_from(reader.buffer_position()).ok()?;
        match reader.read_event().ok()? {
            Event::Start(e) => {
                let name = AsRef::<str>::as_ref(&e.name()).to_string();
                if open.is_none() && name == child && stack.last().is_some_and(|p| p == parent) {
                    open = Some((usize::try_from(reader.buffer_position()).ok()?, stack.len()));
                }
                stack.push(name);
            }
            Event::End(_) => {
                let name = stack.pop()?;
                if let Some((start, depth)) = open
                    && depth == stack.len()
                    && name == child
                {
                    return Some(format!("{}{}{}", &xml[..start], escape(value), &xml[before..]));
                }
            }
            Event::Empty(e) => {
                let name = AsRef::<str>::as_ref(&e.name()).to_string();
                if open.is_none() && name == child && stack.last().is_some_and(|p| p == parent) {
                    let after = usize::try_from(reader.buffer_position()).ok()?;
                    return Some(format!("{}<{child}>{}</{child}>{}", &xml[..before], escape(value), &xml[after..]));
                }
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

/// Escape text for an XML element body.
pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn login(user_hash: &str, password_hash: &str) -> String {
    format!(
        "{HEADER}<body>\n<LoginUser version=\"1.1\">\n<userName>{user_hash}</userName>\n<password>{password_hash}</password>\n<userVer>1</userVer>\n</LoginUser>\n<LoginNet version=\"1.1\">\n<type>LAN</type>\n<udpPort>0</udpPort>\n</LoginNet>\n</body>\n"
    )
}

pub fn channel_extension(channel: u8) -> String {
    format!("{HEADER}<Extension version=\"1.1\">\n<channelId>{channel}</channelId>\n</Extension>\n")
}

/// cmd 36: switch one of the camera's services on or off.
pub fn set_port(port: &str, enable: bool) -> String {
    let tag = format!("{}Port", capitalize(port));
    format!(
        "{HEADER}<body><{tag} version=\"1.1\"><enable>{}</enable></{tag}></body>",
        u8::from(enable)
    )
}

/// cmd 263: siren. `seconds = None` keeps it on until switched off.
pub fn siren(channel: u8, on: bool, times: Option<u32>) -> String {
    match (on, times) {
        (true, Some(times)) => format!(
            "{HEADER}<body>\n<audioPlayInfo version=\"1.1\">\n<channelId>{channel}</channelId>\n<playMode>0</playMode>\n<playDuration>10</playDuration>\n<playTimes>{times}</playTimes>\n<onOff>1</onOff>\n</audioPlayInfo>\n</body>\n"
        ),
        (on, _) => format!(
            "{HEADER}<body>\n<audioPlayInfo version=\"1.1\">\n<channelId>{channel}</channelId>\n<playMode>2</playMode>\n<playDuration>10</playDuration>\n<playTimes>1</playTimes>\n<onOff>{}</onOff>\n</audioPlayInfo>\n</body>\n",
            u8::from(on)
        ),
    }
}

/// cmd 109: a snapshot of `stream` (`main` or `sub`).
pub fn snap(channel: u8, stream: &str) -> String {
    format!(
        "{HEADER}<body>\n<Snap version=\"1.1\">\n<channelId>{channel}</channelId>\n<logicChannel>0</logicChannel>\n<time>0</time>\n<fullFrame>0</fullFrame>\n<streamType>{stream}</streamType>\n</Snap>\n</body>"
    )
}

/// cmd 575: privacy mode ("sleep") on or off.
pub fn set_privacy(on: bool) -> String {
    format!(
        "{HEADER}<body>\n<sleepState version=\"1.1\">\n<operate>2</operate>\n<sleep>{}</sleep>\n</sleepState>\n</body>",
        u8::from(on)
    )
}

/// cmd 18: move (`Left`, `RightUp`, ... as the HTTP API's `PtzCtrl` ops) or `Stop`.
pub fn ptz_control(channel: u8, command: &str, speed: Option<u8>) -> String {
    let speed = speed.map(|s| format!("<speed>{s}</speed>\n")).unwrap_or_default();
    format!(
        "{HEADER}<body>\n<PtzControl version=\"1.1\">\n<channelId>{channel}</channelId>\n<command>{command}</command>\n{speed}</PtzControl>\n</body>"
    )
}

/// cmd 19: go to a saved preset.
pub fn ptz_preset(channel: u8, preset: u32) -> String {
    format!(
        "{HEADER}<body>\n<PtzPreset version=\"1.1\">\n<channelId>{channel}</channelId>\n<presetList>\n<preset>\n<id>{preset}</id>\n<command>toPos</command>\n</preset>\n</presetList>\n</PtzPreset>\n</body>"
    )
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nested_elements_and_text() {
        let xml = format!(
            "{HEADER}<body><AlarmEventList version=\"1.1\"><AlarmEvent version=\"1.1\"><channelId>0</channelId><status>MD</status><AItype>people,dog_cat</AItype></AlarmEvent></AlarmEventList></body>"
        );
        let root = parse(&xml).unwrap();
        assert_eq!(root.name, "body");
        assert_eq!(root.text_of("status"), Some("MD"));
        assert_eq!(root.int_of("channelId"), Some(0));
        let mut events = Vec::new();
        root.find_all("AlarmEvent", &mut events);
        assert_eq!(events.len(), 1);
    }

    #[test]
    fn sets_one_direct_child_and_keeps_the_rest() {
        // The E1 Pro's cmd 289 reply (a placeholder: it has no floodlight),
        // with a duration list nested deeper, as reolink_aio reads them.
        let xml = format!(
            "{HEADER}<body>\n<FloodlightTask version=\"1.1\">\n<channel>0</channel>\n<alarmMode>1</alarmMode>\n<configList><config><duration>30</duration></config></configList>\n<duration>180</duration>\n<schedule>\n<startHour>18</startHour>\n</schedule>\n</FloodlightTask>\n</body>\n"
        );
        let out = with_child_text(&xml, "FloodlightTask", "duration", "300").unwrap();
        assert_eq!(out, xml.replace("<duration>180</duration>", "<duration>300</duration>"));
        assert!(out.contains("<config><duration>30</duration></config>"));
        assert!(out.contains("<FloodlightTask version=\"1.1\">"));
        let empty = with_child_text("<a><b></b></a>", "a", "b", "x&y").unwrap();
        assert_eq!(empty, "<a><b>x&amp;y</b></a>");
        assert_eq!(with_child_text("<a><b/></a>", "a", "b", "1").unwrap(), "<a><b>1</b></a>");
        assert_eq!(with_child_text(&xml, "FloodlightTask", "missing", "1"), None);
        // Only a direct child: `startHour` is the schedule's.
        assert_eq!(with_child_text(&xml, "FloodlightTask", "startHour", "1"), None);
    }

    #[test]
    fn decodes_entities() {
        let root = parse("<a><name>Tom &amp; Jerry</name></a>").unwrap();
        assert_eq!(root.text_of("name"), Some("Tom & Jerry"));
    }

    #[test]
    fn port_template_matches_reolink_aio() {
        assert_eq!(
            set_port("rtsp", true),
            format!("{HEADER}<body><RtspPort version=\"1.1\"><enable>1</enable></RtspPort></body>")
        );
        assert!(set_port("https", false).contains("<HttpsPort version=\"1.1\"><enable>0</enable></HttpsPort>"));
    }

    #[test]
    fn snap_template_matches_reolink_aio() {
        assert_eq!(
            snap(0, "sub"),
            format!(
                "{HEADER}<body>\n<Snap version=\"1.1\">\n<channelId>0</channelId>\n<logicChannel>0</logicChannel>\n<time>0</time>\n<fullFrame>0</fullFrame>\n<streamType>sub</streamType>\n</Snap>\n</body>"
            )
        );
    }

    #[test]
    fn ptz_templates_match_reolink_aio() {
        assert_eq!(
            ptz_control(0, "Left", Some(32)),
            format!(
                "{HEADER}<body>\n<PtzControl version=\"1.1\">\n<channelId>0</channelId>\n<command>Left</command>\n<speed>32</speed>\n</PtzControl>\n</body>"
            )
        );
        assert!(!ptz_control(0, "Stop", None).contains("speed"));
        assert!(ptz_preset(0, 3).contains("<id>3</id>\n<command>toPos</command>"));
    }

    #[test]
    fn privacy_template_matches_reolink_aio() {
        assert_eq!(
            set_privacy(true),
            format!("{HEADER}<body>\n<sleepState version=\"1.1\">\n<operate>2</operate>\n<sleep>1</sleep>\n</sleepState>\n</body>")
        );
        assert!(set_privacy(false).contains("<sleep>0</sleep>"));
    }
}
