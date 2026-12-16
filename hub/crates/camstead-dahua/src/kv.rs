//! Dahua's CGI answers: `key=value` lines (`table.Encode[0].MainFormat[0].Video.Compression=H.264`),
//! `OK` for a write, `Error` for a write the camera declined (Dahua HTTP API
//! V3.26, §3.3 and §4.2.1), and the percent-encoding of what goes in a URL.

/// One answer's `key=value` lines, in the camera's order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Table(Vec<(String, String)>);

impl Table {
    pub fn parse(text: &str) -> Self {
        Self(
            text.lines()
                .filter_map(|line| {
                    let line = line.trim_end_matches('\r');
                    let (k, v) = line.split_once('=')?;
                    let k = k.trim();
                    (!k.is_empty()).then(|| (k.to_string(), v.trim().to_string()))
                })
                .collect(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    /// The first value whose key, lowercased, is `key` lowercased (the
    /// camera's spelling varies: `status.whitelight`, `status.status.WhiteLight`).
    pub fn get_ci(&self, key: &str) -> Option<&str> {
        let key = key.to_ascii_lowercase();
        self.0.iter().find(|(k, _)| k.to_ascii_lowercase() == key).map(|(_, v)| v.as_str())
    }

    /// The first value whose key ends with `suffix`, ignoring case.
    pub fn ending_ci(&self, suffix: &str) -> Option<&str> {
        let suffix = suffix.to_ascii_lowercase();
        self.0
            .iter()
            .find(|(k, _)| k.to_ascii_lowercase().ends_with(&suffix))
            .map(|(_, v)| v.as_str())
    }

    pub fn bool(&self, key: &str) -> Option<bool> {
        match self.get(key)?.to_ascii_lowercase().as_str() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        }
    }

    pub fn int(&self, key: &str) -> Option<i64> {
        let v = self.get(key)?;
        v.parse()
            .ok()
            .or_else(|| v.parse::<f64>().ok().filter(|f| f.is_finite()).map(|f| f.round() as i64))
    }

    /// `(rest of the key, value)` for each key that starts with `prefix`.
    pub fn with_prefix<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
        self.0
            .iter()
            .filter_map(move |(k, v)| k.strip_prefix(prefix).map(|rest| (rest, v.as_str())))
    }

    /// The indexes `n` of `prefix[n]…` keys, in order, once each
    /// (`presets[0].Index` → 0).
    pub fn indexes(&self, prefix: &str) -> Vec<usize> {
        let mut out: Vec<usize> = self
            .with_prefix(prefix)
            .filter_map(|(rest, _)| rest.strip_prefix('[')?.split_once(']')?.0.parse().ok())
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// A write's answer: `OK` (some firmware answers nothing at all).
pub fn ok(body: &str) -> bool {
    let b = body.trim();
    b.is_empty() || b.eq_ignore_ascii_case("ok")
}

/// A `200` whose first line is `Error`: the camera understood the write and
/// declined it (rroller/dahua measured it on an NVR naming a light the
/// channel doesn't have).
pub fn declined(body: &str) -> bool {
    body.trim().lines().next().is_some_and(|l| l.trim().eq_ignore_ascii_case("error"))
}

/// `s` for a URL's query: everything but RFC 3986's unreserved characters as
/// `%XX`. A space must be `%20`: Dahua keeps a `+` as a `+` (measured by
/// rroller/dahua on an NVR's channel titles), and an unencoded `#` ends the
/// URL.
pub fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_key_value_lines() {
        let t = Table::parse(
            "table.Encode[0].MainFormat[0].Video.Compression=H.265\r\ntable.Encode[0].MainFormat[0].Video.FPS=25.000000\r\nnoise\r\nname=a=b\r\n",
        );
        assert_eq!(t.get("table.Encode[0].MainFormat[0].Video.Compression"), Some("H.265"));
        assert_eq!(t.int("table.Encode[0].MainFormat[0].Video.FPS"), Some(25));
        assert_eq!(t.get("name"), Some("a=b"), "only the first = splits");
        assert_eq!(t.get("noise"), None);
        let s = Table::parse("status.status.WhiteLight=Off\nstatus.status.Speaker=On\n");
        assert_eq!(s.ending_ci(".whitelight"), Some("Off"));
        assert_eq!(s.get_ci("STATUS.STATUS.SPEAKER"), Some("On"));
        let p = Table::parse("presets[0].Index=1\npresets[0].Name=Gate\npresets[3].Index=4\n");
        assert_eq!(p.indexes("presets"), vec![0, 3]);
    }

    #[test]
    fn writes_answer_ok_or_error() {
        assert!(ok("OK\r\n"));
        assert!(ok(""));
        assert!(!ok("Error\r\nBad Request!"));
        assert!(declined("Error\r\n"));
        assert!(!declined("OK"));
    }

    #[test]
    fn query_values_are_percent_encoded() {
        assert_eq!(enc("Front door"), "Front%20door");
        assert_eq!(enc("Gate#2+a"), "Gate%232%2Ba");
        assert_eq!(enc("H.264"), "H.264");
        assert_eq!(enc("Café"), "Caf%C3%A9");
    }
}
