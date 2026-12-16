//! The supplement light (`/ISAPI/Image/channels/{ch}/supplementLight`):
//! ColorVu and "smart hybrid" cameras light the scene in white, others in
//! infrared. The hub's light is the white one: on is `supplementLightMode`
//! `colorVuWhiteLight` (the camera lights up when it's dark), with
//! `whiteLightBrightness` set by hand when the hub gives a brightness;
//! off goes back to the mode the camera had (infrared when the hub never
//! saw another). Scrypted's `setSupplementLight` uses the same fields
//! (facts only).

use camstead_core::api::{LightRequest, LightState};

use crate::xml::{self, Edits};

/// The modes the capabilities offer, if one of them is a white light.
pub fn modes(caps: &str) -> Option<Vec<String>> {
    let doc = xml::parse(caps.trim()).ok()?;
    let modes = xml::options(xml::find(doc.root_element(), "supplementLightMode")?);
    white(&modes)?;
    Some(modes)
}

/// The white light's mode among `modes`.
pub fn white(modes: &[String]) -> Option<&str> {
    modes
        .iter()
        .find(|m| m.as_str() == "colorVuWhiteLight")
        .or_else(|| modes.iter().find(|m| m.to_ascii_lowercase().contains("white")))
        .map(String::as_str)
}

/// The mode "off" goes back to when the hub saw no other: infrared, else
/// the camera's smart mode, else none.
pub fn default_off(modes: &[String]) -> &str {
    ["irLight", "eventIntelligence", "close"]
        .into_iter()
        .find(|m| modes.iter().any(|o| o == m))
        .unwrap_or("close")
}

/// What the light does now, and the mode it's in.
pub fn state(text: &str, modes: &[String]) -> Result<(LightState, String), String> {
    let doc = xml::parse(text.trim())?;
    let root = doc.root_element();
    let mode = xml::child_text(root, "supplementLightMode").ok_or("no light mode")?.to_string();
    let on = white(modes).is_some_and(|w| w == mode);
    let brightness = xml::child_u32(root, "whiteLightBrightness").and_then(|b| u8::try_from(b.min(100)).ok());
    Ok((LightState { on, brightness }, mode))
}

/// `text` (the light as read) changed to `req`; `off` is the mode "off"
/// means.
pub fn rewrite(text: &str, req: &LightRequest, modes: &[String], off: &str) -> Result<String, String> {
    let doc = xml::parse(text)?;
    let root = doc.root_element();
    let mut edits = Edits::new();
    let mode = xml::child(root, "supplementLightMode").ok_or("no light mode")?;
    let want = if req.on { white(modes).ok_or("no white light")? } else { off };
    edits.set_text(text, mode, want);
    if let Some(b) = req.brightness {
        let level = xml::child(root, "whiteLightBrightness").ok_or("the light can't be dimmed")?;
        edits.set_text(text, level, &b.min(100).to_string());
        if let Some(regulate) = xml::child(root, "mixedLightBrightnessRegulatMode") {
            edits.set_text(text, regulate, "manual");
        }
    }
    Ok(edits.apply(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIGHT: &str = include_str!("../tests/fixtures/supplement_light.xml");
    const CAPS: &str = include_str!("../tests/fixtures/supplement_light_capabilities.xml");

    #[test]
    fn a_white_light_is_the_hubs_light() {
        let modes = modes(CAPS).unwrap();
        assert_eq!(white(&modes), Some("colorVuWhiteLight"));
        assert_eq!(default_off(&modes), "irLight");
        let (s, mode) = state(LIGHT, &modes).unwrap();
        assert_eq!((s.on, s.brightness, mode.as_str()), (false, Some(50), "eventIntelligence"));
        // Infrared only: no light for the hub.
        assert_eq!(super::modes(&CAPS.replace(",colorVuWhiteLight", "")), None);
    }

    #[test]
    fn on_off_and_dimming_change_only_their_fields() {
        let modes = modes(CAPS).unwrap();
        let on = rewrite(
            LIGHT,
            &LightRequest {
                on: true,
                brightness: Some(80),
            },
            &modes,
            "eventIntelligence",
        )
        .unwrap();
        let (s, _) = state(&on, &modes).unwrap();
        assert_eq!((s.on, s.brightness), (true, Some(80)));
        assert!(on.contains("<mixedLightBrightnessRegulatMode>manual<"));
        // The smart mode's own levels stay.
        assert!(on.contains("<EventIntelligenceModeCfg>\n<brightnessRegulatMode>auto</brightnessRegulatMode>\n<whiteLightBrightness>50<"));
        let off = rewrite(
            &on,
            &LightRequest {
                on: false,
                brightness: None,
            },
            &modes,
            "eventIntelligence",
        )
        .unwrap();
        let (s, mode) = state(&off, &modes).unwrap();
        assert_eq!((s.on, mode.as_str()), (false, "eventIntelligence"));
    }
}
