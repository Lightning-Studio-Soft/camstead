//! Advanced network settings over the HTTPS API (`camstead_core::network`,
//! ADR 0041): `GetLocalLink`/`SetLocalLink` (DHCP or a fixed address, DNS),
//! `GetNetPort`/`SetNetPort` (HTTP, HTTPS, RTSP, RTMP, ONVIF and their
//! ports; Baichuan's `mediaPort`), `GetUpnp`/`SetUpnp` (only ever switched
//! off) and `GetP2p`/`SetP2p` (Reolink's cloud connection, the owner's
//! switch; Camstead never uses Reolink's relay, ADR 0043).
//!
//! The command names are Reolink's documented HTTP API, as reolink_aio
//! reads them (https://github.com/starkillerOG/reolink_aio, MIT License,
//! Copyright (c) 2021 starkillerOG; it reads `GetP2p`, and `SetP2p` is the
//! API guide's); the shapes were read from the E1 Pro (fw 3.1.0.4417,
//! 2026-10-17; docs/qa/2026-10-17-admin-network, docs/qa/2026-10-17-time-p2p).
//! `GetP2p` also answers the camera's UID, which never leaves this module.
//!
//! The hub reaches a Reolink camera over HTTPS, RTSP and Baichuan
//! (`mediaPort`): those are `needed`.

use std::time::Duration;

use camstead_core::driver::DriverError;
use camstead_core::network::{AddressMode, NetworkService, NetworkSettings, ServiceKind};
use serde_json::{Value, json};
use tracing::info;

use crate::http::HttpApi;
use crate::settings::safe_error;

/// `NetPort`'s keys per service: its switch (absent on firmware that has
/// none) and its port.
const SERVICES: [(ServiceKind, Option<&str>, &str); 6] = [
    (ServiceKind::Http, Some("httpEnable"), "httpPort"),
    (ServiceKind::Https, Some("httpsEnable"), "httpsPort"),
    (ServiceKind::Rtsp, Some("rtspEnable"), "rtspPort"),
    (ServiceKind::Rtmp, Some("rtmpEnable"), "rtmpPort"),
    (ServiceKind::Onvif, Some("onvifEnable"), "onvifPort"),
    (ServiceKind::Media, None, "mediaPort"),
];

fn needed(kind: ServiceKind) -> bool {
    matches!(kind, ServiceKind::Https | ServiceKind::Rtsp | ServiceKind::Media)
}

/// The raw replies a write edits.
pub(crate) struct Read {
    pub settings: NetworkSettings,
    link: Value,
    ports: Option<Value>,
}

pub(crate) fn parse(link: &Value, ports: Option<&Value>, upnp: Option<&Value>, p2p: Option<&Value>) -> Option<NetworkSettings> {
    let l = &link["value"]["LocalLink"];
    let s = |v: &Value| v.as_str().unwrap_or("").trim().to_string();
    let mode = match l["type"].as_str()? {
        t if t.eq_ignore_ascii_case("static") => AddressMode::Static,
        _ => AddressMode::Dhcp,
    };
    let mut services = vec![];
    if let Some(p) = ports.map(|p| &p["value"]["NetPort"]) {
        for (kind, switch, port_key) in SERVICES {
            let Some(port) = p[port_key].as_u64().and_then(|n| u16::try_from(n).ok()) else {
                continue;
            };
            let switch = switch.map(|k| &p[k]).filter(|v| v.is_i64() || v.is_u64());
            services.push(NetworkService {
                kind,
                enabled: switch.is_none_or(|v| v.as_i64() == Some(1)),
                port,
                needed: needed(kind),
                always_on: switch.is_none(),
            });
        }
    }
    let flag = |v: Option<&Value>, root: &str| v.and_then(|v| v["value"][root]["enable"].as_i64()).map(|e| e == 1);
    Some(
        NetworkSettings {
            revision: String::new(),
            mode,
            address: s(&l["static"]["ip"]),
            mask: s(&l["static"]["mask"]),
            gateway: s(&l["static"]["gateway"]),
            dns_auto: l["dns"]["auto"].as_i64() == Some(1),
            dns_primary: s(&l["dns"]["dns1"]),
            dns_secondary: s(&l["dns"]["dns2"]),
            mac: l["mac"].as_str().filter(|m| !m.is_empty()).map(|m| m.to_ascii_lowercase()),
            link: l["activeLink"].as_str().map(|a| a.to_ascii_lowercase()),
            services,
            upnp: flag(upnp, "Upnp"),
            p2p: flag(p2p, "P2p"),
            moving: None,
        }
        .sealed(),
    )
}

pub(crate) async fn read(http: &HttpApi) -> Result<Read, DriverError> {
    let cmds = [
        ("GetLocalLink", 0, json!({})),
        ("GetNetPort", 0, json!({})),
        ("GetUpnp", 0, json!({})),
        ("GetP2p", 0, json!({})),
    ];
    let mut replies = http.batch(&cmds).await.map_err(safe_error)?.into_iter();
    let link = replies
        .next()
        .ok_or_else(|| DriverError::Unsupported("network settings".into()))?
        .map_err(safe_error)?;
    let mut optional = || replies.next().and_then(Result::ok);
    let (ports, upnp, p2p) = (optional(), optional(), optional());
    let settings =
        parse(&link, ports.as_ref(), upnp.as_ref(), p2p.as_ref()).ok_or_else(|| DriverError::Unsupported("network settings".into()))?;
    Ok(Read { settings, link, ports })
}

pub async fn get(http: &HttpApi) -> Result<NetworkSettings, DriverError> {
    Ok(read(http).await?.settings)
}

/// The writes that make the camera `next`: `SetNetPort`, `SetUpnp`, then
/// `SetLocalLink` last (its link restarts). Each edits the camera's own
/// object, so fields Camstead doesn't name stay.
pub(crate) fn edits(read: &Read, next: &NetworkSettings) -> Result<Vec<(&'static str, Value)>, DriverError> {
    let cur = &read.settings;
    let mut out = vec![];
    if next.services != cur.services {
        let mut p = read
            .ports
            .as_ref()
            .map(|p| p["value"]["NetPort"].clone())
            .ok_or_else(|| DriverError::Unsupported("ports".into()))?;
        for s in &next.services {
            let Some((_, switch, port_key)) = SERVICES.iter().find(|(k, ..)| *k == s.kind) else {
                continue;
            };
            p[*port_key] = json!(s.port);
            if let Some(key) = switch
                && !s.always_on
            {
                p[*key] = json!(u8::from(s.enabled));
            }
        }
        out.push(("SetNetPort", json!({ "NetPort": p })));
    }
    if next.upnp != cur.upnp
        && let Some(on) = next.upnp
    {
        out.push(("SetUpnp", json!({ "Upnp": { "enable": u8::from(on) } })));
    }
    // Only the switch: the UID is the camera's own.
    if next.p2p != cur.p2p
        && let Some(on) = next.p2p
    {
        out.push(("SetP2p", json!({ "P2p": { "enable": u8::from(on) } })));
    }
    let link_changes = next.mode != cur.mode
        || next.address != cur.address
        || next.mask != cur.mask
        || next.gateway != cur.gateway
        || next.dns_auto != cur.dns_auto
        || next.dns_primary != cur.dns_primary
        || next.dns_secondary != cur.dns_secondary;
    if link_changes {
        let mut l = read.link["value"]["LocalLink"].clone();
        l["type"] = json!(match next.mode {
            AddressMode::Dhcp => "DHCP",
            AddressMode::Static => "Static",
        });
        if next.mode == AddressMode::Static {
            l["static"]["ip"] = json!(next.address);
            l["static"]["mask"] = json!(next.mask);
            l["static"]["gateway"] = json!(next.gateway);
        }
        l["dns"]["auto"] = json!(u8::from(next.dns_auto));
        if !next.dns_auto {
            l["dns"]["dns1"] = json!(next.dns_primary);
            l["dns"]["dns2"] = json!(if next.dns_secondary.is_empty() {
                &next.dns_primary
            } else {
                &next.dns_secondary
            });
        }
        // Read only: the camera says which link it uses and its MAC.
        if let Some(o) = l.as_object_mut() {
            o.remove("activeLink");
            o.remove("mac");
        }
        out.push(("SetLocalLink", json!({ "LocalLink": l })));
    }
    Ok(out)
}

/// Writes `next` (checked by the hub against `current`, a fresh read).
/// `None`: the link was written and the camera doesn't answer where it was
/// (it moved, or is still restarting its network).
pub async fn set(http: &HttpApi, current: &NetworkSettings, next: &NetworkSettings) -> Result<Option<NetworkSettings>, DriverError> {
    let read = read(http).await?;
    if read.settings.revision != current.revision {
        return Err(DriverError::SettingChanged);
    }
    let writes = edits(&read, next)?;
    let mut link_written = false;
    for (cmd, param) in writes {
        if cmd == "SetLocalLink" {
            info!("camera network link written; it restarts its network");
            // The camera may drop the connection before it answers: then
            // the hub follows it (it may have taken the change).
            match http.cmd_within(cmd, 0, param, Duration::from_secs(8)).await {
                Ok(_) => {}
                Err(crate::Error::Api { code, .. }) if code != -6 => {
                    return Err(DriverError::InvalidSetting("the camera refused it".into()));
                }
                Err(e) => {
                    info!("no answer to the link change ({e}); following the camera");
                    return Ok(None);
                }
            }
            link_written = true;
            continue;
        }
        http.cmd(cmd, 0, param).await.map_err(|e| match e {
            crate::Error::Api { code: -9 | -26 | -17, .. } => DriverError::Unsupported("network setting".into()),
            crate::Error::Api { .. } => DriverError::InvalidSetting("the camera refused it".into()),
            other => safe_error(other),
        })?;
    }
    let after = match get(http).await {
        Ok(after) => after,
        Err(_) if link_written => return Ok(None),
        Err(e) => return Err(e),
    };
    if !next.shows(&after) {
        if link_written {
            // Still restarting, or somewhere else now.
            return Ok(None);
        }
        return Err(DriverError::SettingChanged);
    }
    Ok(Some(after))
}

#[cfg(test)]
mod tests {
    use super::*;
    use camstead_core::network::{AddressChange, NetworkPatch, ServicePatch};

    /// The reset E1 Pro (fw 3.1.0.4417, 2026-10-17), made-up MAC.
    fn link_reply() -> Value {
        json!({"cmd":"GetLocalLink","code":0,"value":{"LocalLink":{"activeLink":"Wifi","dns":{"auto":1,"dns1":"192.168.1.1","dns2":"192.168.1.1"},
               "mac":"EC:71:DB:00:00:01","static":{"gateway":"192.168.1.1","ip":"192.168.1.157","mask":"255.255.255.0"},"type":"DHCP"}}})
    }

    fn ports_reply() -> Value {
        json!({"cmd":"GetNetPort","code":0,"value":{"NetPort":{"httpEnable":0,"httpPort":80,"httpsEnable":1,"httpsPort":443,"mediaPort":9000,
               "onvifEnable":0,"onvifPort":8000,"rtmpEnable":0,"rtmpPort":1935,"rtspEnable":1,"rtspPort":554}}})
    }

    fn read_of() -> Read {
        let upnp = json!({"value":{"Upnp":{"enable":0}}});
        let p2p = json!({"value":{"P2p":{"enable":1,"uid":"NOT-A-UID"}}});
        Read {
            settings: parse(&link_reply(), Some(&ports_reply()), Some(&upnp), Some(&p2p)).unwrap(),
            link: link_reply(),
            ports: Some(ports_reply()),
        }
    }

    fn patch(s: &NetworkSettings) -> NetworkPatch {
        NetworkPatch {
            revision: s.revision.clone(),
            mode: None,
            address: None,
            mask: None,
            gateway: None,
            dns_auto: None,
            dns_primary: None,
            dns_secondary: None,
            services: None,
            upnp: None,
            p2p: None,
        }
    }

    #[test]
    fn reads_the_e1_pros_network() {
        let s = read_of().settings;
        assert_eq!(s.mode, AddressMode::Dhcp);
        assert_eq!(
            (s.address.as_str(), s.mask.as_str(), s.gateway.as_str()),
            ("192.168.1.157", "255.255.255.0", "192.168.1.1")
        );
        assert!(s.dns_auto);
        assert_eq!(s.mac.as_deref(), Some("ec:71:db:00:00:01"));
        assert_eq!(s.link.as_deref(), Some("wifi"));
        let on: Vec<_> = s.services.iter().filter(|x| x.enabled).map(|x| x.kind).collect();
        assert_eq!(on, vec![ServiceKind::Https, ServiceKind::Rtsp, ServiceKind::Media]);
        assert!(s.services.iter().filter(|x| x.needed).all(|x| x.enabled));
        assert!(s.service(ServiceKind::Media).unwrap().always_on);
        assert_eq!((s.upnp, s.p2p), (Some(false), Some(true)));
        // The P2P uid never crosses into the API type.
        assert!(!serde_json::to_string(&s).unwrap().contains("NOT-A-UID"));
    }

    #[test]
    fn writes_go_services_first_and_the_link_last() {
        let r = read_of();
        let s = &r.settings;
        let next = s
            .after(&NetworkPatch {
                mode: Some(AddressMode::Static),
                address: Some("192.168.1.60".into()),
                dns_auto: Some(false),
                services: Some(vec![ServicePatch {
                    kind: ServiceKind::Onvif,
                    enabled: Some(true),
                    port: None,
                }]),
                ..patch(s)
            })
            .unwrap();
        assert_eq!(s.address_change(&next), AddressChange::To("192.168.1.60".parse().unwrap()));
        let writes = edits(&r, &next).unwrap();
        let cmds: Vec<_> = writes.iter().map(|(c, _)| *c).collect();
        assert_eq!(cmds, vec!["SetNetPort", "SetLocalLink"]);
        let ports = &writes[0].1["NetPort"];
        assert_eq!((ports["onvifEnable"].clone(), ports["httpsEnable"].clone()), (json!(1), json!(1)));
        assert_eq!(ports["mediaPort"], 9000);
        let link = &writes[1].1["LocalLink"];
        assert_eq!(link["type"], "Static");
        assert_eq!(link["static"]["ip"], "192.168.1.60");
        assert_eq!(link["dns"], json!({"auto": 0, "dns1": "192.168.1.1", "dns2": "192.168.1.1"}));
        assert!(link.get("mac").is_none() && link.get("activeLink").is_none());
        // Nothing that changes, nothing sent.
        assert!(edits(&r, s).unwrap().is_empty());
        // UPnP off, alone.
        let mut open = read_of();
        open.settings.upnp = Some(true);
        open.settings = open.settings.clone().sealed();
        let off = open
            .settings
            .after(&NetworkPatch {
                upnp: Some(false),
                ..patch(&open.settings)
            })
            .unwrap();
        let writes = edits(&open, &off).unwrap();
        assert_eq!(writes, vec![("SetUpnp", json!({"Upnp": {"enable": 0}}))]);
        // The cloud connection off, alone, without the UID; and back on.
        let p2p_off = s
            .after(&NetworkPatch {
                p2p: Some(false),
                ..patch(s)
            })
            .unwrap();
        assert_eq!(edits(&r, &p2p_off).unwrap(), vec![("SetP2p", json!({"P2p": {"enable": 0}}))]);
        let mut closed = read_of();
        closed.settings.p2p = Some(false);
        closed.settings = closed.settings.clone().sealed();
        let p2p_on = closed
            .settings
            .after(&NetworkPatch {
                p2p: Some(true),
                ..patch(&closed.settings)
            })
            .unwrap();
        assert_eq!(edits(&closed, &p2p_on).unwrap(), vec![("SetP2p", json!({"P2p": {"enable": 1}}))]);
    }
}
