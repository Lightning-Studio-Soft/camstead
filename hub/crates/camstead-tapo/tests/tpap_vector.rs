//! TPAP's SPAKE2+ against pytapo's own code (`tests/fixtures/tpap_vector.json`,
//! made by `make_tpap_vector.py` from pytapo's `spake2p.py`, MIT): the same
//! inputs give the same share, confirmations and session key, and the
//! fake camera's side agrees with it.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use camstead_tapo::spake2p::{Client, apply_extra_crypt, device};
use serde_json::Value;

fn vector() -> Value {
    serde_json::from_str(include_str!("fixtures/tpap_vector.json")).unwrap()
}

fn bytes32(hex_str: &str) -> [u8; 32] {
    hex::decode(hex_str).unwrap().try_into().unwrap()
}

#[test]
fn the_port_gives_pytapos_numbers() {
    let v = vector();
    let passcode = camstead_tapo::crypto::md5_hex(v["password"].as_str().unwrap().as_bytes());
    assert_eq!(passcode, v["passcode"].as_str().unwrap());
    let credential = apply_extra_crypt(&passcode, &v["register"]["extra_crypt"]).unwrap();
    assert_eq!(
        credential,
        v["credential"].as_str().unwrap(),
        "SHA-256-crypt as the app's sha256Shadow"
    );
    let user_random = B64.decode(v["userRandom"].as_str().unwrap()).unwrap();
    let client = Client::new(
        &v["register"],
        &user_random,
        &credential,
        &bytes32(v["clientRandom"].as_str().unwrap()),
    )
    .unwrap();
    assert_eq!(B64.encode(&client.share), v["userShare"].as_str().unwrap());
    assert_eq!(B64.encode(&client.confirm), v["userConfirm"].as_str().unwrap());
    let confirm = B64.decode(v["deviceConfirm"].as_str().unwrap()).unwrap();
    assert!(client.device_confirmed(&confirm));
    let (key, nonce) = client.session_key();
    assert_eq!(hex::encode(key), v["key"].as_str().unwrap());
    assert_eq!(hex::encode(nonce), v["nonce"].as_str().unwrap());
}

#[test]
fn the_fake_cameras_side_matches_pytapos() {
    let v = vector();
    let reg = &v["register"];
    let salt = B64.decode(reg["dev_salt"].as_str().unwrap()).unwrap();
    let dev = device::Device::new(
        v["credential"].as_str().unwrap(),
        &salt,
        reg["iterations"].as_u64().unwrap() as u32,
        &bytes32(v["deviceRandomScalar"].as_str().unwrap()),
    );
    assert_eq!(B64.encode(&dev.share), reg["dev_share"].as_str().unwrap());
    let share = B64.decode(v["userShare"].as_str().unwrap()).unwrap();
    let confirm = B64.decode(v["userConfirm"].as_str().unwrap()).unwrap();
    let user_random = B64.decode(v["userRandom"].as_str().unwrap()).unwrap();
    let dev_random = B64.decode(reg["dev_random"].as_str().unwrap()).unwrap();
    let (dev_confirm, key, nonce) = dev.finish(&user_random, &dev_random, &share, &confirm).unwrap();
    assert_eq!(B64.encode(dev_confirm), v["deviceConfirm"].as_str().unwrap());
    assert_eq!(
        (hex::encode(key), hex::encode(nonce)),
        (v["key"].as_str().unwrap().to_string(), v["nonce"].as_str().unwrap().to_string())
    );
}
