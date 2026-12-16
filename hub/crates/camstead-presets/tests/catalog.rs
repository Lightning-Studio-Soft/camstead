//! `catalog.json` parses, and every entry is valid (`Catalog::problems`):
//! unique ids, templates that fill into plain `rtsp://` links without a
//! login before the host, recorders that use their channel, setup lines
//! within the app's copy rules, sources that start at the research.

use camstead_core::catalog::{CloudPassword, PresetKind, Verification};
use camstead_presets::template::{Vars, fill};
use camstead_presets::{OnvifState, catalog};

#[test]
fn the_catalog_parses_and_every_entry_is_valid() {
    let c = catalog();
    let problems = c.problems();
    assert!(problems.is_empty(), "catalog.json:\n{}", problems.join("\n"));
    assert!(c.presets.len() >= 100, "{} presets", c.presets.len());
}

#[test]
fn the_default_list_leaves_out_what_the_hub_cant_add() {
    let c = catalog();
    let listed: Vec<_> = c.presets.iter().filter(|p| p.listed()).collect();
    assert!(listed.len() >= 80, "{} listed", listed.len());
    for p in &listed {
        assert!(p.verified >= Verification::Community, "{}", p.id);
        assert!(p.unlisted.is_none(), "{}", p.id);
    }
    for id in [
        "verkada-rtsp",
        "meraki",
        "bosch-smart-home",
        "mobotix-mx5",
        "yoosee",
        "arecont",
        "unifi-standalone",
    ] {
        let p = c.get(id).unwrap_or_else(|| panic!("{id}"));
        assert!(!p.listed(), "{id} is left out");
    }
    // The wire form: brands by name, unverified ones only with `all`.
    let wire = c.wire(false);
    let names: Vec<&str> = wire.brands.iter().map(|b| b.name.as_str()).collect();
    let mut sorted = names.clone();
    sorted.sort_by_key(|n| n.to_lowercase());
    assert_eq!(names, sorted);
    assert!(names.contains(&"Hikvision") && names.contains(&"TP-Link Tapo") && names.contains(&"Reolink"));
    assert!(!names.contains(&"Cisco Meraki"));
    assert!(wire.brands.iter().flat_map(|b| &b.presets).all(|p| p.unlisted.is_none()));
    let all = c.wire(true);
    let meraki = all.brands.iter().find(|b| b.name == "Cisco Meraki").unwrap();
    assert_eq!(
        meraki.presets[0].unlisted.as_deref(),
        Some("needs a toggle in Meraki's cloud dashboard")
    );
    let hik = wire.brands.iter().find(|b| b.name == "Hikvision").unwrap();
    assert_eq!(
        hik.presets.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        ["hikvision", "hikvision-nvr", "hikvision-legacy"]
    );
    assert!(hik.aliases.contains(&"HiWatch".to_string()));
}

#[test]
fn the_brands_the_research_names_first_fill_as_documented() {
    let c = catalog();
    let at = |id: &str, ch: u16| {
        let p = c.get(id).unwrap();
        let r = p.rtsp.as_ref().unwrap();
        let v = Vars {
            host: "192.0.2.10",
            port: r.ports[0],
            channel: ch,
        };
        (fill(&r.main, &v).unwrap(), r.sub.as_ref().map(|s| fill(s, &v).unwrap()))
    };
    assert_eq!(
        at("hikvision", 1),
        (
            "rtsp://192.0.2.10:554/Streaming/Channels/101".into(),
            Some("rtsp://192.0.2.10:554/Streaming/Channels/102".into())
        )
    );
    assert_eq!(at("hikvision-nvr", 7).0, "rtsp://192.0.2.10:554/Streaming/Channels/701");
    assert_eq!(
        at("dahua-nvr", 3).1.unwrap(),
        "rtsp://192.0.2.10:554/cam/realmonitor?channel=3&subtype=1"
    );
    assert_eq!(at("tapo", 1).0, "rtsp://192.0.2.10:554/stream1");
    assert_eq!(at("swann", 2).0, "rtsp://192.0.2.10:554/ch02/0");
    assert_eq!(at("milesight-nvr", 1).1.unwrap(), "rtsp://192.0.2.10:554/ch_400");
    assert_eq!(
        at("hanwha-nvr", 1).0,
        "rtsp://192.0.2.10:558/LiveChannel/0/media.smp/ProfileUsage=Record"
    );
}

/// `contracts/fixtures/hub/catalog*.json` are the real catalog's entries,
/// so the app's tests and the demo hub see what a hub sends.
#[test]
fn the_contract_fixtures_are_the_catalogs_own_entries() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../contracts/fixtures/hub");
    for (file, all) in [
        ("catalog.json", false),
        ("catalog_all.json", true),
        ("catalog_xprotect.json", false),
    ] {
        let raw = std::fs::read_to_string(dir.join(file)).unwrap();
        let fixture: camstead_core::catalog::CatalogResponse = serde_json::from_str(&raw).unwrap();
        let real = catalog().wire(all);
        for b in &fixture.brands {
            let rb = real
                .brands
                .iter()
                .find(|r| r.name == b.name)
                .unwrap_or_else(|| panic!("{file}: {}", b.name));
            assert_eq!(b.aliases, rb.aliases, "{file}: {}'s aliases", b.name);
            // Only `catalog.json` carries them; the others are older cuts.
            if b.popular.is_some() || b.ready.is_some() {
                assert_eq!(b.popular, rb.popular, "{file}: {}'s popular rank", b.name);
                assert_eq!(b.ready, rb.ready, "{file}: {}'s ready lines", b.name);
            }
            for p in &b.presets {
                let rp = rb
                    .presets
                    .iter()
                    .find(|r| r.id == p.id)
                    .unwrap_or_else(|| panic!("{file}: {}", p.id));
                assert_eq!(p, rp, "{file}: {}", p.id);
            }
        }
    }
}

/// The app's demo hub keeps a copy of the catalog
/// (`app/lib/core/hub/demo_catalog.dart`): it must be this one. Skipped
/// when no app is next to the hub (the hub's Docker build).
#[test]
fn the_demo_hubs_copy_is_the_catalog() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../app/lib/core/hub/demo_catalog.dart");
    let Ok(dart) = std::fs::read_to_string(&path) else {
        eprintln!("SKIPPED: no app next to the hub");
        return;
    };
    let start = dart.find("'''").expect("a multi-line string") + 3;
    let end = dart[start..].find("'''").expect("its end") + start;
    let copy: serde_json::Value = serde_json::from_str(&dart[start..end]).expect("JSON");
    let real = serde_json::to_value(catalog().wire(false)).unwrap();
    assert!(
        copy == real,
        "demo_catalog.dart is stale: run `cargo run -q -p camstead-presets --example catalog_wire` and paste its brands"
    );
}

#[test]
fn presets_the_app_treats_specially() {
    let c = catalog();
    let reolink = c.get("reolink").unwrap();
    assert_eq!(reolink.driver.as_deref(), Some("reolink"));
    assert!(reolink.rtsp.is_none() && reolink.listed());
    // UniFi Protect: the hub's own driver with the console's API key
    // (ADR 0056), and one camera by its link without a key.
    let unifi = c.get("unifi-protect").unwrap();
    assert_eq!(unifi.driver.as_deref(), Some("unifi"));
    assert!(unifi.api_key && !unifi.link && unifi.rtsp.is_none() && unifi.listed());
    let wire = unifi.wire();
    assert!(wire.api_key && wire.default_user.is_none());
    assert_eq!(wire.setup, ["New API key: Settings, Control Plane, Integrations"]);
    assert!(
        c.presets
            .iter()
            .filter(|p| p.id != "unifi-protect" && p.id != "home-assistant")
            .all(|p| !p.api_key)
    );
    // Home Assistant (ADR 0075): the same form, worded for its access token.
    let ha = c.get("home-assistant").unwrap();
    assert!(ha.api_key && ha.token && !unifi.token && ha.listed());
    assert!(c.presets.iter().filter(|p| p.id != "home-assistant").all(|p| !p.token));
    for id in ["unifi-protect-link", "eufy", "eufy-homebase", "dw-spectrum", "switchbot-doorbell"] {
        let p = c.get(id).unwrap();
        assert!(p.link && p.rtsp.is_none() && p.link_hint.is_some(), "{id}");
    }
    let xm = c.get("xiongmai").unwrap();
    assert!(xm.rtsp.as_ref().unwrap().login_in_path);
    assert_eq!(xm.native.as_deref(), Some("xiongmai"), "DVRIP first (ADR 0057)");
    let hik = c.get("hikvision").unwrap();
    assert_eq!(hik.lockout.map(|l| (l.tries, l.minutes)), Some((5, 30)));
    assert_eq!(hik.onvif.as_ref().unwrap().state, Some(OnvifState::NeedsUser));
    assert!(!hik.onvif_first(), "a separate ONVIF user: the admin login goes to RTSP only");
    let tapo = c.get("tapo").unwrap();
    assert!(tapo.onvif_first());
    assert_eq!(tapo.onvif.as_ref().unwrap().port, Some(2020));
    assert_eq!(tapo.setup[0], "In the Tapo app: Camera Account");
    // Tapo (ADR 0059): the TP-Link password beside the Camera Account for
    // wired cameras, alone for battery cameras and hubs.
    assert_eq!(tapo.native.as_deref(), Some("tapo"));
    assert_eq!(tapo.wire().cloud_password, Some(CloudPassword::Optional));
    let battery = c.get("tapo-battery").unwrap();
    assert_eq!(battery.driver.as_deref(), Some("tapo"));
    assert!(battery.listed() && battery.rtsp.is_none());
    assert_eq!(battery.wire().cloud_password, Some(CloudPassword::Only));
    assert!(
        c.presets
            .iter()
            .filter(|p| p.cloud_password.is_some())
            .all(|p| p.brand == "TP-Link Tapo"),
        "only Tapo asks for it"
    );
    let foscam = c.get("foscam").unwrap();
    assert_eq!(foscam.rtsp.as_ref().unwrap().ports, [88, 554]);
    for p in c.presets.iter().filter(|p| p.kind == PresetKind::Recorder) {
        assert!(p.channels.is_some(), "{}", p.id);
    }
}

/// "Get it ready" (the app's sheet before a brand's form): every brand the
/// default list shows has its lines, the first 25 brands are the Popular
/// section in order, and Tapo names both menu paths.
#[test]
fn the_brands_have_get_it_ready_lines_and_a_popular_section() {
    let wire = catalog().wire(false);
    for b in &wire.brands {
        let ready = b.ready.as_ref().unwrap_or_else(|| panic!("{} has no ready lines", b.name));
        assert!((1..=6).contains(&ready.steps.len()), "{}: {} steps", b.name, ready.steps.len());
        // The link goes out only with a high or medium match.
        if ready.confidence == camstead_core::catalog::Confidence::Low {
            assert_eq!(ready.url, None, "{} is a low match: no url on the wire", b.name);
        }
    }
    let mut popular: Vec<_> = wire.brands.iter().filter_map(|b| b.popular.map(|n| (n, b.name.as_str()))).collect();
    popular.sort();
    assert_eq!(popular.len(), 25, "the Popular section has 25 brands");
    assert_eq!(popular[0], (1, "Reolink"));
    assert_eq!(popular[1], (2, "TP-Link Tapo"));
    assert!(
        popular.iter().enumerate().all(|(i, (n, _))| *n as usize == i + 1),
        "ranks run 1 to 25 with none missing"
    );

    let tapo = wire.brands.iter().find(|b| b.name == "TP-Link Tapo").unwrap();
    let steps = tapo.ready.as_ref().unwrap().steps.join("\n");
    assert!(steps.contains("Third-Party Services"), "the newer menu path: {steps}");
    assert!(steps.contains("Tapo Lab"), "the older menu path: {steps}");
    assert_eq!(tapo.ready.as_ref().unwrap().confidence, camstead_core::catalog::Confidence::High);
    assert!(
        tapo.ready
            .as_ref()
            .unwrap()
            .url
            .as_deref()
            .is_some_and(|u| u.starts_with("https://www.tp-link.com/"))
    );

    // Reolink: Camstead does the setup, so the sheet has no page to open.
    let reolink = wire.brands.iter().find(|b| b.name == "Reolink").unwrap();
    assert_eq!(reolink.ready.as_ref().unwrap().url, None);
}

/// A step may say a price (`$`): the demo hub's copy is a raw Dart string
/// (`app/tool/demo_catalog.sh`), so nothing needs escaping.
#[test]
fn a_step_may_name_a_price() {
    let wire = catalog().wire(false);
    let nest = wire.brands.iter().find(|b| b.name == "Google Nest").unwrap();
    let steps = &nest.ready.as_ref().unwrap().steps;
    assert!(steps.iter().any(|s| s == "Pay the $5 Device Access fee"), "{steps:?}");
    assert!(catalog().problems().is_empty(), "{:?}", catalog().problems());
    let mut c = catalog().clone();
    c.ready[0].steps = vec!["Pay the $5 fee".into(), "Not this; or that".into()];
    let problems = c.problems();
    assert!(!problems.iter().any(|p| p.contains("$5 fee")), "{problems:?}");
    assert!(problems.iter().any(|p| p.contains("Not this; or that")), "{problems:?}");
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../app/lib/core/hub/demo_catalog.dart");
    if let Ok(dart) = std::fs::read_to_string(path) {
        assert!(dart.contains("const _demoCatalog = r'''"), "the demo copy is a raw string");
    }
}

/// A low match keeps no page on the wire, even if the catalog entry has one
/// (`Ready::wire`), and the catalog itself refuses one (`problems`).
#[test]
fn a_low_match_sends_no_url() {
    use camstead_core::catalog::Confidence;
    let ready = |confidence, url: Option<&str>| camstead_presets::catalog::Ready {
        brand: "X".into(),
        steps: vec!["Do it".into()],
        url: url.map(str::to_owned),
        confidence,
        notes: None,
    };
    assert_eq!(ready(Confidence::Low, Some("https://example.com/")).wire().url, None);
    assert_eq!(
        ready(Confidence::Medium, Some("https://example.com/")).wire().url.as_deref(),
        Some("https://example.com/")
    );
    assert_eq!(ready(Confidence::High, Some(" ")).wire().url, None);
    let low = catalog()
        .wire(true)
        .brands
        .iter()
        .filter(|b| b.ready.as_ref().is_some_and(|r| r.confidence == Confidence::Low))
        .count();
    assert!(low > 30, "{low} low matches");
    let mut c = catalog().clone();
    c.ready[0].confidence = Confidence::Low;
    c.ready[0].url = Some("https://example.com/".into());
    assert!(
        c.problems().iter().any(|p| p.contains("a low match has no url")),
        "{:?}",
        c.problems()
    );
}
