//! The camera's own rules (ADR 0042) on a real camera, through the driver's
//! own code (`camstead_reolink::rules`). One request at a time; never a
//! siren, nothing else written.
//!
//! ```text
//! CAM_USER=… CAM_PASS=… cargo run -p camstead-reolink --example rules_probe -- <host> <private dir> [toggle <rule id>]
//! ```
//!
//! - Always: whether the camera says it has rules (HTTPS `GetAbility`'s
//!   `supportIfttt`, Baichuan 199's `linkages`), then what 685 lists and
//!   668 reads for each rule. Raw replies go in `<private dir>` (a
//!   `private/` folder): `abilities_199.xml`, `rules_685.xml`,
//!   `rule_<id>_before.xml`.
//! - `toggle <id>`: switches that rule to the other state (667), reads it
//!   back, switches it back, reads it again (`rule_<id>_after.xml`) and
//!   checks the camera's reply is byte for byte what it was. Only for a
//!   rule the owner agreed to switch.
//!
//! `CAM_USER` is the login's user (default `admin`); an empty `CAM_PASS`
//! as admin is a reset camera's factory login.

use std::path::PathBuf;

use camstead_reolink::baichuan::{BaichuanClient, Credentials, DEFAULT_PORT};
use camstead_reolink::http::HttpApi;
use camstead_reolink::rules;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

#[tokio::main]
async fn main() -> Res<()> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let host = args.first().ok_or("usage: rules_probe <host> <private dir> [toggle <id>]")?.clone();
    let dir = PathBuf::from(args.get(1).ok_or("give a private/ folder for the raw replies")?);
    if !dir.components().any(|part| part.as_os_str() == "private") {
        return Err("raw camera replies must be saved under private/".into());
    }
    std::fs::create_dir_all(&dir)?;
    let toggle: Option<u32> = match (args.get(2).map(String::as_str), args.get(3)) {
        (Some("toggle"), Some(id)) => Some(id.parse()?),
        (None, _) => None,
        _ => return Err("the only action is `toggle <rule id>`".into()),
    };
    let creds = Credentials {
        username: std::env::var("CAM_USER").unwrap_or_else(|_| "admin".into()),
        password: std::env::var("CAM_PASS")?,
    };

    // What the camera says it has.
    let http = HttpApi::new(&host, 443, creds.clone())?;
    let ability = http
        .cmd("GetAbility", 0, serde_json::json!({ "User": { "userName": http.username() } }))
        .await;
    // HTTPS isn't needed after this: its session goes now, not in an hour.
    http.logout().await;
    let ifttt = ability.as_ref().ok().and_then(|v| find_ver(v, "supportIfttt")).unwrap_or(0);
    println!(
        "HTTPS GetAbility supportIfttt: ver {ifttt}{}",
        if ability.is_err() { " (GetAbility failed)" } else { "" }
    );
    let bc = BaichuanClient::connect(&host, DEFAULT_PORT, &creds).await?;
    match bc.request(rules::ABILITIES, None, "").await {
        Ok(reply) => {
            std::fs::write(dir.join("abilities_199.xml"), &reply)?;
            println!("Baichuan 199 linkages (channel 0): {}", rules::has_linkages(&reply, 0));
        }
        Err(e) => println!("Baichuan 199: {e}"),
    }

    // What it lists and reads.
    let reply = match bc.request(rules::LIST, Some(0), "").await {
        Ok(r) => r,
        Err(e) => {
            println!("Baichuan 685 (the rules' ids): {e}");
            println!("result: no rules of its own on this camera");
            return Ok(());
        }
    };
    std::fs::write(dir.join("rules_685.xml"), &reply)?;
    let ids = rules::parse_ids(&reply)?;
    println!("685 lists {} rule id(s): {ids:?}", ids.len());
    let mut raw = std::collections::BTreeMap::new();
    for id in &ids {
        let r = bc.request(rules::GET, Some(0), &rules::get_body(*id)).await?;
        std::fs::write(dir.join(format!("rule_{id}_before.xml")), &r)?;
        match rules::parse_rule(&r)? {
            Some(rule) => println!("  rule {}: {:?} {}", rule.id, rule.name, if rule.enabled { "on" } else { "off" }),
            None => println!("  rule {id}: no rule in the reply"),
        }
        raw.insert(*id, r);
    }
    println!(
        "result: {} rule(s) through the driver: {:?}",
        ids.len(),
        rules::list(&bc, 0).await.map(|r| r.rules)
    );

    let Some(id) = toggle else { return Ok(()) };
    let before = raw.get(&id).ok_or("no such rule on the camera")?;
    let was = rules::parse_rule(before)?.ok_or("the rule doesn't read")?.enabled;
    for want in [!was, was] {
        let after = rules::set(&bc, 0, id, want).await?;
        let now = after.rules.iter().find(|r| r.id == id).ok_or("the rule went")?;
        println!("  switched {}: reads {}", on(want), on(now.enabled));
        if now.enabled != want {
            return Err(format!("rule {id} didn't switch {}", on(want)).into());
        }
    }
    let after = bc.request(rules::GET, Some(0), &rules::get_body(id)).await?;
    std::fs::write(dir.join(format!("rule_{id}_after.xml")), &after)?;
    if &after == before {
        println!("result: rule {id} switched and put back; its reply is byte for byte as before");
        Ok(())
    } else {
        Err(format!("rule {id}'s reply differs after the round trip (see {})", dir.display()).into())
    }
}

fn on(b: bool) -> &'static str {
    if b { "on" } else { "off" }
}

/// `ver` of `key` anywhere in a GetAbility reply.
fn find_ver(v: &serde_json::Value, key: &str) -> Option<i64> {
    match v {
        serde_json::Value::Object(m) => m
            .get(key)
            .and_then(|k| k["ver"].as_i64())
            .or_else(|| m.values().find_map(|x| find_ver(x, key))),
        serde_json::Value::Array(a) => a.iter().find_map(|x| find_ver(x, key)),
        _ => None,
    }
}
