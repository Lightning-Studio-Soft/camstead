//! Operator helpers.
//!
//!   cargo run -p camstead-local --bin camstead-admin -- gen-signing-key <kid>
//!       prints a KeyMaterial JSON array for SSM `/camstead/{env}/auth/signing_keys`
//!   cargo run -p camstead-local --bin camstead-admin -- rotate-signing-key <kid> < current.json
//!       prints the array with a new active key and the old ones kept for verification
//!
//! Rotation: put the rotated array in SSM, let every function cold-start
//! (update their config or wait), and drop the old key after 15 minutes
//! (the access-token lifetime) with another rotation edit.

use camstead_platform::jwt::KeyMaterial;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let kid = || {
        args.get(1)
            .cloned()
            .unwrap_or_else(|| format!("k-{}", chrono::Utc::now().format("%Y%m%d")))
    };
    match args.first().map(String::as_str) {
        Some("gen-signing-key") => {
            println!(
                "{}",
                serde_json::to_string(&vec![KeyMaterial::generate(kid())?])?
            );
        }
        Some("rotate-signing-key") => {
            let mut current: Vec<KeyMaterial> = serde_json::from_reader(std::io::stdin())?;
            for k in &mut current {
                k.active = false;
            }
            current.push(KeyMaterial::generate(kid())?);
            println!("{}", serde_json::to_string(&current)?);
        }
        _ => {
            eprintln!(
                "usage: camstead-admin gen-signing-key [kid] | rotate-signing-key [kid] < keys.json"
            );
            std::process::exit(2);
        }
    }
    Ok(())
}
