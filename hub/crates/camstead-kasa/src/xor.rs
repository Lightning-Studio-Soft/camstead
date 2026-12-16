//! Kasa's local protocol on TCP 9999 (`get_sysinfo`), for a camera's model,
//! name and MAC: JSON enciphered with an XOR autokey (the first key 171,
//! each ciphertext byte the next key), framed by a four-byte big-endian
//! length. Described by softScheck's tplink-smartplug (Apache-2.0); a KC
//! camera answers `IOT.IPCAMERA`. Best effort: a camera that doesn't
//! answer is added without them.

use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const FIRST_KEY: u8 = 171;

pub fn encrypt(plain: &[u8]) -> Vec<u8> {
    let mut key = FIRST_KEY;
    plain
        .iter()
        .map(|p| {
            let c = key ^ p;
            key = c;
            c
        })
        .collect()
}

pub fn decrypt(cipher: &[u8]) -> Vec<u8> {
    let mut key = FIRST_KEY;
    cipher
        .iter()
        .map(|c| {
            let p = key ^ c;
            key = *c;
            p
        })
        .collect()
}

/// A request as it goes on TCP: its length, then the enciphered JSON.
pub fn frame(json: &str) -> Vec<u8> {
    let body = encrypt(json.as_bytes());
    let mut out = (u32::try_from(body.len()).unwrap_or(u32::MAX)).to_be_bytes().to_vec();
    out.extend_from_slice(&body);
    out
}

/// What `get_sysinfo` says of a camera.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SysInfo {
    pub model: Option<String>,
    pub alias: Option<String>,
    pub mac: Option<String>,
    pub device_id: Option<String>,
    pub firmware: Option<String>,
    pub kind: Option<String>,
}

pub fn read_sysinfo(v: &Value) -> SysInfo {
    let s = &v["system"]["get_sysinfo"];
    let get = |k: &str| s[k].as_str().map(str::to_string).filter(|x| !x.is_empty());
    SysInfo {
        model: get("model"),
        alias: get("alias").or_else(|| get("dev_name")),
        mac: get("mac"),
        device_id: get("deviceId"),
        firmware: get("sw_ver"),
        kind: get("type").or_else(|| get("mic_type")),
    }
}

/// `get_sysinfo` from `host:port`, or nothing within `wait`.
pub async fn sysinfo(host: &str, port: u16, wait: Duration) -> Option<SysInfo> {
    let ask = async {
        let mut tcp = TcpStream::connect((host, port)).await.ok()?;
        tcp.write_all(&frame(r#"{"system":{"get_sysinfo":{}}}"#)).await.ok()?;
        let mut len = [0u8; 4];
        tcp.read_exact(&mut len).await.ok()?;
        let n = usize::try_from(u32::from_be_bytes(len)).ok()?;
        if n > 64 * 1024 {
            return None;
        }
        let mut body = vec![0u8; n];
        tcp.read_exact(&mut body).await.ok()?;
        let v: Value = serde_json::from_slice(&decrypt(&body)).ok()?;
        Some(read_sysinfo(&v))
    };
    tokio::time::timeout(wait, ask).await.ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_autokey_round_trips_as_described() {
        let plain = br#"{"system":{"get_sysinfo":{}}}"#;
        let c = encrypt(plain);
        // softScheck's description: the first byte is 171 ^ '{'.
        assert_eq!(c[0], 171 ^ b'{');
        assert_eq!(c[1], c[0] ^ b'"');
        assert_eq!(decrypt(&c), plain);
        let f = frame("{}");
        assert_eq!(&f[..4], &[0, 0, 0, 2]);
        let v: Value = serde_json::json!({ "system": { "get_sysinfo": {
            "type": "IOT.IPCAMERA", "model": "KC120(EU)", "alias": "Kasa Cam", "mac": "50:C7:BF:00:00:01", "deviceId": "8006ABCDEF", "sw_ver": "2.3.6" } } });
        let s = read_sysinfo(&v);
        assert_eq!(
            (s.model.as_deref(), s.alias.as_deref(), s.kind.as_deref()),
            (Some("KC120(EU)"), Some("Kasa Cam"), Some("IOT.IPCAMERA"))
        );
    }
}
