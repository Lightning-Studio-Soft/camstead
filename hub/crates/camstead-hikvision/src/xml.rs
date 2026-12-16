//! Reading ISAPI's XML by local names (devices disagree on the namespace:
//! `isapi.org/ver20`, `hikvision.com/ver20`, `psialliance.org` on old
//! ones), and changing a document by splicing its text, so everything the
//! hub doesn't touch goes back to the device exactly as it came.

use std::ops::Range;

use roxmltree::{Document, Node};

pub type Doc<'a> = Document<'a>;

/// The namespace the hub writes (the devices accept their own too).
pub const NS: &str = "http://www.isapi.org/ver20/XMLSchema";

pub fn parse(text: &str) -> Result<Doc<'_>, String> {
    Document::parse(text).map_err(|e| format!("not XML: {e}"))
}

/// The first element below `node` (itself included) called `name`.
pub fn find<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.descendants().find(|n| n.is_element() && n.tag_name().name() == name)
}

/// Every element below `node` called `name`.
pub fn find_all<'a, 'i: 'a>(node: Node<'a, 'i>, name: &'a str) -> impl Iterator<Item = Node<'a, 'i>> + 'a {
    node.descendants().filter(move |n| n.is_element() && n.tag_name().name() == name)
}

/// A direct child element called `name`.
pub fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|n| n.is_element() && n.tag_name().name() == name)
}

/// Every direct child element called `name`.
pub fn children<'a, 'i: 'a>(node: Node<'a, 'i>, name: &'a str) -> impl Iterator<Item = Node<'a, 'i>> + 'a {
    node.children().filter(move |n| n.is_element() && n.tag_name().name() == name)
}

/// Down a chain of direct children: `path(root, &["Video", "videoCodecType"])`.
pub fn path<'a, 'i>(node: Node<'a, 'i>, names: &[&str]) -> Option<Node<'a, 'i>> {
    names.iter().try_fold(node, |n, name| child(n, name))
}

/// An element's own text, trimmed (`None` when empty).
pub fn own_text<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    node.text().map(str::trim).filter(|t| !t.is_empty())
}

/// The text of the first element below `node` called `name`.
pub fn text<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    find(node, name).and_then(own_text)
}

/// The text of a direct child.
pub fn child_text<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    child(node, name).and_then(own_text)
}

pub fn child_u32(node: Node<'_, '_>, name: &str) -> Option<u32> {
    child_text(node, name)?.parse().ok()
}

pub fn child_bool(node: Node<'_, '_>, name: &str) -> Option<bool> {
    match child_text(node, name)? {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

/// A capability's choices: `<videoCodecType opt="H.264,H.265">`.
pub fn options(node: Node<'_, '_>) -> Vec<String> {
    node.attribute("opt")
        .map(|o| o.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect())
        .unwrap_or_default()
}

/// A capability's bounds: `<presetName min="0" max="32">`.
pub fn bounds(node: Node<'_, '_>) -> Option<(i64, i64)> {
    Some((
        node.attribute("min")?.trim().parse().ok()?,
        node.attribute("max")?.trim().parse().ok()?,
    ))
}

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// Changes to a document's source, applied together.
#[derive(Debug, Default)]
pub struct Edits {
    edits: Vec<(Range<usize>, String)>,
}

impl Edits {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    /// `element`'s text becomes `value` (escaped here); its attributes and
    /// everything around it stay.
    pub fn set_text(&mut self, src: &str, element: Node<'_, '_>, value: &str) {
        let value = escape(value);
        match element.children().find(|n| n.is_text()) {
            Some(t) if element.children().count() == 1 => self.edits.push((t.range(), value)),
            // `<a/>`, `<a></a>` or mixed content: the element again, with
            // its start tag as written.
            _ => {
                let range = element.range();
                let whole = &src[range.clone()];
                let start_tag = whole.split_once('>').map_or(whole, |(s, _)| s).trim_end_matches('/');
                let name = start_tag
                    .trim_start_matches('<')
                    .split(|c: char| c.is_whitespace())
                    .next()
                    .unwrap_or_default();
                self.edits.push((range, format!("{start_tag}>{value}</{name}>")));
            }
        }
    }

    /// `xml` goes in just before `element`'s end tag.
    pub fn append_child(&mut self, src: &str, element: Node<'_, '_>, xml: &str) {
        let range = element.range();
        let whole = &src[range.clone()];
        if whole.ends_with("/>") {
            // `<list/>`: opened and closed around the new child.
            let start_tag = whole.trim_end_matches("/>").trim_end();
            let name = start_tag
                .trim_start_matches('<')
                .split(|c: char| c.is_whitespace())
                .next()
                .unwrap_or_default();
            self.edits.push((range, format!("{start_tag}>{xml}</{name}>")));
        } else {
            let close = whole.rfind("</").map_or(range.end, |i| range.start + i);
            self.edits.push((close..close, xml.to_string()));
        }
    }

    /// `element` goes, with everything in it.
    pub fn remove(&mut self, element: Node<'_, '_>) {
        self.edits.push((element.range(), String::new()));
    }

    /// `element` becomes `xml`.
    pub fn replace(&mut self, element: Node<'_, '_>, xml: &str) {
        self.edits.push((element.range(), xml.to_string()));
    }

    /// The source with every change in it. Changes must not overlap.
    pub fn apply(mut self, src: &str) -> String {
        self.edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        let mut out = src.to_string();
        for (range, with) in self.edits {
            out.replace_range(range, &with);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<StreamingChannel version="2.0" xmlns="http://www.hikvision.com/ver20/XMLSchema">
<id>101</id>
<Video><videoCodecType>H.265</videoCodecType><SmartCodec><enabled>true</enabled></SmartCodec><SVC><enabled/></SVC></Video>
<Audio><audioCompressionType>G.711ulaw</audioCompressionType></Audio>
</StreamingChannel>"#;

    #[test]
    fn reads_by_local_name_whatever_the_namespace() {
        let doc = parse(DOC).unwrap();
        let root = doc.root_element();
        assert_eq!(child_text(root, "id"), Some("101"));
        assert_eq!(path(root, &["Video", "videoCodecType"]).and_then(own_text), Some("H.265"));
        assert_eq!(text(root, "audioCompressionType"), Some("G.711ulaw"));
        assert_eq!(
            path(root, &["Video", "SmartCodec"]).and_then(|n| child_bool(n, "enabled")),
            Some(true)
        );
        assert!(path(root, &["Video", "nothing"]).is_none());
    }

    #[test]
    fn edits_change_only_what_they_name() {
        let doc = parse(DOC).unwrap();
        let root = doc.root_element();
        let mut e = Edits::new();
        e.set_text(DOC, path(root, &["Video", "videoCodecType"]).unwrap(), "H.264");
        e.set_text(DOC, path(root, &["Video", "SmartCodec", "enabled"]).unwrap(), "false");
        e.set_text(DOC, path(root, &["Video", "SVC", "enabled"]).unwrap(), "false");
        let out = e.apply(DOC);
        assert_eq!(
            out,
            DOC.replace("H.265", "H.264")
                .replace("<SmartCodec><enabled>true", "<SmartCodec><enabled>false")
                .replace("<SVC><enabled/>", "<SVC><enabled>false</enabled>")
        );
        parse(&out).unwrap();
    }

    #[test]
    fn children_go_in_before_the_end_tag_and_values_are_escaped() {
        let src = "<a><list><x>1</x></list><empty/></a>";
        let doc = parse(src).unwrap();
        let root = doc.root_element();
        let mut e = Edits::new();
        e.append_child(src, child(root, "list").unwrap(), "<x>2</x>");
        e.append_child(src, child(root, "empty").unwrap(), "<y/>");
        assert_eq!(e.apply(src), "<a><list><x>1</x><x>2</x></list><empty><y/></empty></a>");
        assert_eq!(escape("a<b & \"c\""), "a&lt;b &amp; &quot;c&quot;");
        let src = "<n>old</n>";
        let doc = parse(src).unwrap();
        let mut e = Edits::new();
        e.set_text(src, doc.root_element(), "<new>");
        assert_eq!(e.apply(src), "<n>&lt;new&gt;</n>");
    }
}
