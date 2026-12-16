//! The driver kit's tree is permissive (Apache-2.0), so what a driver
//! builds on stays usable under any licence: every crate the driver SDK or
//! this kit links, on any platform, is Apache-2.0, MIT, BSD, ISC or
//! similar. A hub crate (`camstead-core`, `camstead-extdriver`,
//! `camstead-rtsp`…) or any copyleft crate (GPL, AGPL, LGPL, MPL) in the
//! trees fails. `cargo tree` lists them with their licences.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

/// Licences a driver can link under any licence of its own.
const PERMISSIVE: &[&str] = &[
    "0BSD",
    "Apache-2.0",
    "BSD-1-Clause",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "BSL-1.0",
    "CC0-1.0",
    "CDLA-Permissive-2.0",
    "ISC",
    "MIT",
    "MIT-0",
    "Unicode-3.0",
    "Unicode-DFS-2016",
    "Unlicense",
    "Zlib",
];

/// Each crate in the trees of `packages`, with its licence.
fn licences(packages: &[&str]) -> BTreeMap<String, String> {
    let mut cmd = Command::new(env!("CARGO"));
    cmd.current_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")).args([
        "tree",
        "--target",
        "all",
        "-e",
        "normal,build,dev",
        "--prefix",
        "none",
        "--format",
        "{p}\t{l}",
    ]);
    for p in packages {
        cmd.args(["-p", p]);
    }
    let out = cmd.output().expect("cargo runs");
    assert!(out.status.success(), "cargo tree: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let (name, licence) = l.split_once('\t').unwrap_or((l, ""));
            (name.to_string(), licence.trim_end_matches(" (*)").trim().to_string())
        })
        .collect()
}

/// Whether an SPDX expression lets a driver use the crate under permissive
/// terms only: `A OR B` needs one side, `A AND B` both, `A WITH exception`
/// is A. The older `A/B` means `A OR B`. Unknown or malformed is no.
fn permissive(expr: &str) -> bool {
    let spaced = expr.replace('/', " OR ").replace('(', " ( ").replace(')', " ) ");
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    let mut pos = 0;
    matches!(any_of(&tokens, &mut pos), Some(true)) && pos == tokens.len()
}

fn any_of(t: &[&str], pos: &mut usize) -> Option<bool> {
    let mut ok = all_of(t, pos)?;
    while t.get(*pos) == Some(&"OR") {
        *pos += 1;
        ok |= all_of(t, pos)?;
    }
    Some(ok)
}

fn all_of(t: &[&str], pos: &mut usize) -> Option<bool> {
    let mut ok = one(t, pos)?;
    while t.get(*pos) == Some(&"AND") {
        *pos += 1;
        ok &= one(t, pos)?;
    }
    Some(ok)
}

fn operator(token: &str) -> bool {
    matches!(token, "(" | ")" | "AND" | "OR" | "WITH")
}

fn one(t: &[&str], pos: &mut usize) -> Option<bool> {
    let token = *t.get(*pos)?;
    *pos += 1;
    if token == "(" {
        let ok = any_of(t, pos)?;
        if t.get(*pos) != Some(&")") {
            return None;
        }
        *pos += 1;
        return Some(ok);
    }
    if operator(token) {
        return None;
    }
    if t.get(*pos) == Some(&"WITH") {
        // An exception only adds permissions (LLVM-exception).
        if operator(t.get(*pos + 1)?) {
            return None;
        }
        *pos += 2;
    }
    Some(PERMISSIVE.contains(&token))
}

#[test]
fn licences_are_read_as_spdx() {
    for ok in [
        "Apache-2.0",
        "MIT OR Apache-2.0",
        "MIT/Apache-2.0",
        "(MIT OR Apache-2.0) AND Unicode-3.0",
        "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT",
        "MIT OR Apache-2.0 OR LGPL-2.1-or-later",
        "Unlicense OR MIT",
    ] {
        assert!(permissive(ok), "{ok}");
    }
    for no in [
        "AGPL-3.0-only",
        "MPL-2.0",
        "LGPL-2.1",
        "MIT AND GPL-3.0",
        "(MIT OR MPL-2.0) AND GPL-3.0",
        "",
        "MIT OR",
        "(MIT",
        "Apache-2.0 WITH",
        "Proprietary",
    ] {
        assert!(!permissive(no), "{no}");
    }
}

#[test]
fn the_sdk_and_the_kit_link_only_permissive_crates() {
    let found = licences(&["camstead-driver-sdk", "camstead-driver-kit"]);
    for (name, licence) in &found {
        println!("{licence:<52} {name}");
    }
    let ours = ["camstead-driver-kit", "camstead-driver-sdk", "camstead-driver-types"];
    for o in ours {
        assert!(
            found.iter().any(|(n, l)| n.starts_with(&format!("{o} v")) && l == "Apache-2.0"),
            "{o} isn't in the trees as Apache-2.0"
        );
    }
    let hub_crate = |n: &str| n.starts_with("camstead-") && !ours.iter().any(|o| n.starts_with(&format!("{o} v")));
    let bad: Vec<String> = found
        .iter()
        .filter(|(n, l)| !permissive(l) || hub_crate(n))
        .map(|(n, l)| format!("{n}: {}", if l.is_empty() { "no licence" } else { l }))
        .collect();
    assert!(
        bad.is_empty(),
        "the driver SDK and kit must link no hub crate and only permissively licensed ones, so drivers can use any licence:\n{}",
        bad.join("\n")
    );
}
