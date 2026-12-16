//! Privacy mode as a privacy mask over the whole picture
//! (`/ISAPI/System/Video/inputs/channels/{ch}/privacyMask`). Hikvision
//! cameras don't sleep like Reolink's privacy mode; a mask the size of the
//! picture blanks every stream and picture at the camera. The state lives
//! on the camera: privacy is on while masks are on and one of them covers
//! the picture. On adds such a mask in a free slot (the owner's own masks
//! stay), off removes it, and leaves masks on only if the owner has others.

use crate::xml::{self, Edits};

/// The mask slots a camera has when it doesn't say.
const DEFAULT_SLOTS: u32 = 4;

struct Region {
    id: u32,
    enabled: bool,
    full: bool,
}

/// The picture's extent in the mask's coordinates.
fn screen(root: roxmltree::Node<'_, '_>) -> (u32, u32) {
    let size = xml::child(root, "normalizedScreenSize");
    let w = size.and_then(|s| xml::child_u32(s, "normalizedScreenWidth")).unwrap_or(1000);
    let h = size.and_then(|s| xml::child_u32(s, "normalizedScreenHeight")).unwrap_or(1000);
    (w, h)
}

fn regions(root: roxmltree::Node<'_, '_>, (w, h): (u32, u32)) -> Vec<Region> {
    xml::find_all(root, "PrivacyMaskRegion")
        .filter_map(|r| {
            let id = xml::child_u32(r, "id")?;
            let points: Vec<(u32, u32)> = xml::find_all(r, "RegionCoordinates")
                .filter_map(|c| Some((xml::child_u32(c, "positionX")?, xml::child_u32(c, "positionY")?)))
                .collect();
            let (xs, ys): (Vec<u32>, Vec<u32>) = points.into_iter().unzip();
            // Within 1 % of every edge.
            let full = !xs.is_empty()
                && xs.iter().min().is_some_and(|x| *x <= w / 100)
                && xs.iter().max().is_some_and(|x| *x >= w - w / 100)
                && ys.iter().min().is_some_and(|y| *y <= h / 100)
                && ys.iter().max().is_some_and(|y| *y >= h - h / 100);
            Some(Region {
                id,
                enabled: xml::child_bool(r, "enabled") != Some(false),
                full,
            })
        })
        .collect()
}

/// Privacy is on: masks on, one of them over the whole picture.
pub fn is_on(text: &str) -> Result<bool, String> {
    let doc = xml::parse(text.trim())?;
    let root = doc.root_element();
    let enabled = xml::child_bool(root, "enabled") == Some(true);
    Ok(enabled && regions(root, screen(root)).iter().any(|r| r.enabled && r.full))
}

/// The document with privacy switched `on`.
pub fn switch(text: &str, on: bool) -> Result<String, String> {
    let doc = xml::parse(text)?;
    let root = doc.root_element();
    let size = screen(root);
    let regions = regions(root, size);
    let enabled = xml::child(root, "enabled").ok_or("no mask switch")?;
    let list = xml::child(root, "PrivacyMaskRegionList");
    let mut edits = Edits::new();
    if on {
        edits.set_text(text, enabled, "true");
        if let Some(full) = regions.iter().find(|r| r.full) {
            if !full.enabled
                && let Some(node) = xml::find_all(root, "PrivacyMaskRegion")
                    .find(|n| xml::child_u32(*n, "id") == Some(full.id))
                    .and_then(|n| xml::child(n, "enabled"))
            {
                edits.set_text(text, node, "true");
            }
        } else {
            let slots = list
                .and_then(|l| l.attribute("size"))
                .and_then(|s| s.parse().ok())
                .unwrap_or(DEFAULT_SLOTS);
            let id = (1..=slots)
                .find(|id| regions.iter().all(|r| r.id != *id))
                .ok_or("every mask slot is used: remove a mask on the camera first")?;
            let (w, h) = size;
            let point =
                |x: u32, y: u32| format!("<RegionCoordinates><positionX>{x}</positionX><positionY>{y}</positionY></RegionCoordinates>");
            let region = format!(
                "<PrivacyMaskRegion><id>{id}</id><enabled>true</enabled><RegionCoordinatesList>{}{}{}{}</RegionCoordinatesList></PrivacyMaskRegion>",
                point(0, 0),
                point(w, 0),
                point(w, h),
                point(0, h)
            );
            match list {
                Some(list) => edits.append_child(text, list, &region),
                None => edits.append_child(text, root, &format!("<PrivacyMaskRegionList>{region}</PrivacyMaskRegionList>")),
            }
        }
    } else {
        for node in xml::find_all(root, "PrivacyMaskRegion") {
            if regions.iter().any(|r| r.full && xml::child_u32(node, "id") == Some(r.id)) {
                edits.remove(node);
            }
        }
        let others = regions.iter().any(|r| r.enabled && !r.full);
        edits.set_text(text, enabled, if others { "true" } else { "false" });
    }
    Ok(edits.apply(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MASK: &str = include_str!("../tests/fixtures/privacy_mask.xml");

    #[test]
    fn privacy_adds_a_mask_over_the_picture_and_takes_it_away() {
        assert!(!is_on(MASK).unwrap());
        let on = switch(MASK, true).unwrap();
        assert!(is_on(&on).unwrap());
        // The owner's mask is still there, and the new one is slot 2.
        assert!(on.contains("<positionX>40</positionX>"));
        assert!(on.contains("<PrivacyMaskRegion><id>2</id><enabled>true</enabled>"));
        assert!(on.contains("<positionX>704</positionX><positionY>576</positionY>"));
        // On again changes nothing that matters.
        assert!(is_on(&switch(&on, true).unwrap()).unwrap());
        let off = switch(&on, false).unwrap();
        assert!(!is_on(&off).unwrap());
        assert!(!off.contains("<id>2</id>"));
        let doc = xml::parse(off.trim()).unwrap();
        assert_eq!(
            xml::child_bool(doc.root_element(), "enabled"),
            Some(true),
            "the owner's own mask keeps masks on"
        );
    }

    #[test]
    fn without_masks_of_its_own_off_turns_masks_off() {
        let bare = r#"<PrivacyMask><enabled>false</enabled><PrivacyMaskRegionList/></PrivacyMask>"#;
        let on = switch(bare, true).unwrap();
        assert!(is_on(&on).unwrap());
        assert!(on.contains("<positionX>1000</positionX><positionY>1000</positionY>"));
        let off = switch(&on, false).unwrap();
        assert_eq!(
            off,
            "<PrivacyMask><enabled>false</enabled><PrivacyMaskRegionList></PrivacyMaskRegionList></PrivacyMask>"
        );
        // Every slot taken.
        let full: String = (1..=4)
            .map(|id| format!("<PrivacyMaskRegion><id>{id}</id><enabled>true</enabled></PrivacyMaskRegion>"))
            .collect();
        let crowded = format!("<PrivacyMask><enabled>true</enabled><PrivacyMaskRegionList>{full}</PrivacyMaskRegionList></PrivacyMask>");
        assert!(switch(&crowded, true).is_err());
    }
}
