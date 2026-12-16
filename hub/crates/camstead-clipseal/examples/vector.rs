//! Prints `contracts/fixtures/recording/sealed_to_key.json` from its fixed
//! inputs (run it again only if the format changes).
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;

fn main() {
    let seed: [u8; 32] = std::array::from_fn(|i| i as u8);
    let ephemeral: [u8; 32] = std::array::from_fn(|i| (32 + i) as u8);
    let salt: [u8; 16] = std::array::from_fn(|i| (100 + i) as u8);
    let object = "r7/0192a8f0-0000-7000-8000-0000000000a1/0192a8f0-0000-7000-8000-00000000c001/sub/2026-10-14/1791985707821_103925_c_01a13aad-8122-757d-91e0-7dddf7e12d7c.mp4.sealed";
    let plain = "A camera's clip, sealed with your key.";
    let public = camstead_clipseal::public_key(&seed).unwrap();
    let sealed = camstead_clipseal::seal_with(&public, object, plain.as_bytes(), &ephemeral, &salt, 16).unwrap();
    let v = serde_json::json!({
        "seed": B64.encode(seed),
        "publicKey": B64.encode(public),
        "keyId": camstead_clipseal::key_id_text(&public),
        "ephemeralSeed": B64.encode(ephemeral),
        "salt": B64.encode(salt),
        "chunkSize": 16,
        "objectKey": object,
        "plain": plain,
        "sealed": B64.encode(&sealed),
    });
    println!("{}", serde_json::to_string_pretty(&v).unwrap());
}
