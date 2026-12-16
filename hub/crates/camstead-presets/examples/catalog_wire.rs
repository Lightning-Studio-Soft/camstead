//! Prints `GET /v1/catalog`'s answer (`--all`: with the presets left out
//! by default). The app's demo hub keeps a copy of it
//! (`app/lib/core/hub/demo_catalog.dart`, checked by `tests/catalog.rs`):
//!
//! `cargo run -q -p camstead-presets --example catalog_wire > /tmp/wire.json`

fn main() {
    let all = std::env::args().any(|a| a == "--all");
    let wire = camstead_presets::catalog().wire(all);
    println!("{}", serde_json::to_string(&wire).expect("the catalog serialises"));
}
