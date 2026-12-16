//! SRP-6a as HAP's pair-setup uses it (RFC 5054's conventions): the
//! 3072-bit group with generator 5, SHA-512, user name `Pair-Setup`, the
//! setup code (`123-45-678`, with its dashes) as the password.
//!
//! - `k = H(N | PAD(g))`, `x = H(s | H(I | ":" | P))`, `u = H(PAD(A) | PAD(B))`
//! - `K = H(S)`, `S` without leading zero bytes
//! - `M1 = H(H(N) xor H(g) | H(I) | s | A | B | K)`, `A` and `B` without
//!   leading zeros; `M2 = H(PAD(A) | M1 | K)`
//!
//! Accessories differ where a value has a leading zero byte (Apple's ADK
//! pads `A` in `M2`; HAP-python hashes `A` as sent and drops a leading zero
//! of `K`), so the client picks its secret again until `A` and `K` have
//! none: every reading of the rules then agrees. Checked against the HAP
//! specification's test vectors (as Apple's HomeKitADK tests them, Apache
//! 2.0) in the tests below.

use num_bigint::BigUint;
use sha2::{Digest, Sha512};
use thiserror::Error;

/// The group's prime (RFC 5054 appendix A, 3072 bits).
const N_HEX: &str = concat!(
    "FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E08",
    "8A67CC74020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B",
    "302B0A6DF25F14374FE1356D6D51C245E485B576625E7EC6F44C42E9",
    "A637ED6B0BFF5CB6F406B7EDEE386BFB5A899FA5AE9F24117C4B1FE6",
    "49286651ECE45B3DC2007CB8A163BF0598DA48361C55D39A69163FA8",
    "FD24CF5F83655D23DCA3AD961C62F356208552BB9ED529077096966D",
    "670C354E4ABC9804F1746C08CA18217C32905E462E36CE3BE39E772C",
    "180E86039B2783A2EC07A28FB5C55DF06F4C52C9DE2BCBF695581718",
    "3995497CEA956AE515D2261898FA051015728E5A8AAAC42DAD33170D",
    "04507A33A85521ABDF1CBA64ECFB850458DBEF0A8AEA71575D060C7D",
    "B3970F85A6E1E4C7ABF5AE8CDB0933D71E8C94E04A25619DCEE3D226",
    "1AD2EE6BF12FFA06D98A0864D87602733EC86A64521F2B18177B200C",
    "BBE117577A615D6C770988C0BAD946E208E24FA074E5AB3143DB5BFC",
    "E0FD108E4B82D120A93AD2CAFFFFFFFFFFFFFFFF",
);
const G: u32 = 5;
/// `N`'s length in bytes.
pub const N_LEN: usize = 384;
/// HAP's SRP user name.
pub const USER: &[u8] = b"Pair-Setup";

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SrpError {
    #[error("the accessory's public key isn't valid")]
    BadPublicKey,
    #[error("no usable secret was found")]
    NoSecret,
}

fn n() -> BigUint {
    BigUint::parse_bytes(N_HEX.as_bytes(), 16).expect("the prime parses")
}

fn h(parts: &[&[u8]]) -> [u8; 64] {
    let mut d = Sha512::new();
    for p in parts {
        d.update(p);
    }
    d.finalize().into()
}

/// `v` as `N_LEN` bytes, zeros first.
fn pad(v: &BigUint) -> Vec<u8> {
    let b = v.to_bytes_be();
    let mut out = vec![0u8; N_LEN.saturating_sub(b.len())];
    out.extend_from_slice(&b);
    out
}

/// Bytes without leading zeros.
fn trim(b: &[u8]) -> &[u8] {
    let z = b.iter().take_while(|x| **x == 0).count();
    &b[z..]
}

fn k() -> BigUint {
    BigUint::from_bytes_be(&h(&[&pad(&n()), &pad(&BigUint::from(G))]))
}

fn x(salt: &[u8], user: &[u8], password: &[u8]) -> BigUint {
    BigUint::from_bytes_be(&h(&[salt, &h(&[user, b":", password])]))
}

/// `H(N) xor H(g)`.
fn h_ng() -> [u8; 64] {
    let hn = h(&[&n().to_bytes_be()]);
    let hg = h(&[&BigUint::from(G).to_bytes_be()]);
    let mut out = [0u8; 64];
    for i in 0..64 {
        out[i] = hn[i] ^ hg[i];
    }
    out
}

fn m1(user: &[u8], salt: &[u8], a_pub: &[u8], b_pub: &[u8], key: &[u8; 64]) -> [u8; 64] {
    h(&[&h_ng(), &h(&[user]), salt, trim(a_pub), trim(b_pub), key])
}

fn m2(a_pub: &BigUint, m1: &[u8; 64], key: &[u8; 64]) -> [u8; 64] {
    h(&[&pad(a_pub), m1, key])
}

/// The controller's side of one pair-setup, after the accessory's salt and
/// public key (M2).
#[derive(Clone)]
pub struct ClientProof {
    /// `A`, to send (384 bytes, never a leading zero).
    pub public: Vec<u8>,
    /// `M1`, to send.
    pub proof: [u8; 64],
    /// The `M2` the accessory must answer.
    pub expected: [u8; 64],
    /// `K`, the shared session key.
    pub key: [u8; 64],
}

impl std::fmt::Debug for ClientProof {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientProof").finish_non_exhaustive()
    }
}

/// The client's computation with secret `a` (32 bytes).
fn client_with(user: &[u8], password: &[u8], salt: &[u8], b_pub: &[u8], a: &[u8]) -> Result<(BigUint, ClientProof), SrpError> {
    let n = n();
    let b = BigUint::from_bytes_be(b_pub);
    if &b % &n == BigUint::ZERO {
        return Err(SrpError::BadPublicKey);
    }
    let a = BigUint::from_bytes_be(a);
    let g = BigUint::from(G);
    let a_pub = g.modpow(&a, &n);
    let u = BigUint::from_bytes_be(&h(&[&pad(&a_pub), &pad(&b)]));
    let x = x(salt, user, password);
    let v = g.modpow(&x, &n);
    let kv = (k() * v) % &n;
    let base = ((&b + &n) - kv) % &n;
    let s = base.modpow(&(a + u * x), &n);
    let key = h(&[&s.to_bytes_be()]);
    let public = a_pub.to_bytes_be();
    let proof = m1(user, salt, &public, b_pub, &key);
    let expected = m2(&a_pub, &proof, &key);
    Ok((
        a_pub,
        ClientProof {
            public,
            proof,
            expected,
            key,
        },
    ))
}

/// The controller's proof for `password` against the accessory's `salt`
/// and public key `b_pub`. `random` fills a fresh 32-byte secret; it is
/// drawn again until `A` and `K` have no leading zero byte.
pub fn client(password: &[u8], salt: &[u8], b_pub: &[u8], mut random: impl FnMut(&mut [u8])) -> Result<ClientProof, SrpError> {
    for _ in 0..64 {
        let mut a = [0u8; 32];
        random(&mut a);
        let (_, proof) = client_with(USER, password, salt, b_pub, &a)?;
        if proof.public.len() == N_LEN && proof.key[0] != 0 {
            return Ok(proof);
        }
    }
    Err(SrpError::NoSecret)
}

/// The accessory's side (the fake camera's): a verifier for the setup code
/// and a secret `b`.
pub struct Server {
    salt: Vec<u8>,
    v: BigUint,
    b: BigUint,
    b_pub: BigUint,
}

/// What the accessory makes of the controller's `A` and `M1`.
pub struct ServerCheck {
    /// The controller's proof was right: the accessory's `M2` and the key.
    pub verified: Option<([u8; 64], [u8; 64])>,
}

impl Server {
    pub fn new(password: &[u8], salt: &[u8], b: &[u8]) -> Self {
        let n = n();
        let g = BigUint::from(G);
        let v = g.modpow(&x(salt, USER, password), &n);
        let b = BigUint::from_bytes_be(b);
        let b_pub = (k() * &v + g.modpow(&b, &n)) % &n;
        Self {
            salt: salt.to_vec(),
            v,
            b,
            b_pub,
        }
    }

    pub fn salt(&self) -> &[u8] {
        &self.salt
    }

    /// `B`, padded to 384 bytes as Apple's ADK sends it.
    pub fn public(&self) -> Vec<u8> {
        pad(&self.b_pub)
    }

    /// Checks the controller's `A` and `M1`.
    pub fn verify(&self, a_pub: &[u8], proof: &[u8]) -> ServerCheck {
        let n = n();
        let a = BigUint::from_bytes_be(a_pub);
        if &a % &n == BigUint::ZERO {
            return ServerCheck { verified: None };
        }
        let u = BigUint::from_bytes_be(&h(&[&pad(&a), &pad(&self.b_pub)]));
        let s = (&a * self.v.modpow(&u, &n)).modpow(&self.b, &n);
        let key = h(&[&s.to_bytes_be()]);
        let expected = m1(USER, &self.salt, a_pub, &self.b_pub.to_bytes_be(), &key);
        if expected.as_slice() != proof {
            return ServerCheck { verified: None };
        }
        ServerCheck {
            verified: Some((m2(&a, &expected, &key), key)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The HAP specification's SRP test vectors (RFC 5054's values with
    // the 3072-bit group and SHA-512), as Apple's HomeKitADK tests them.
    const A_SECRET: &str = "60975527035cf2ad1989806f0407210bc81edc04e2762a56afd529ddda2d4393";
    const SALT: &str = "beb25379d1a8581eb5a727673a2441ee";
    const V: &str = "9b5e061701ea7aeb39cf6e3519655a853cf94c75caf2555ef1faf759bb79cb477014e04a88d68ffc05323891d4c205b8de81c2f203d8fad1b24d2c109737f1bebbd71f912447c4a03c26b9fad8edb3e780778e302529ed1ee138ccfc36d4ba313cc48b14ea8c22a0186b222e655f2df5603fd75df76b3b08ff8950069add03a754ee4ae88587cce1bfde36794dbae4592b7b904f442b041cb17aebad1e3aebe3cbe99de65f4bb1fa00b0e7af06863db53b02254ec66e781e3b62a8212c86beb0d50b5ba6d0b478d8c4e9bbcec21765326fbd14058d2bbde2c33045f03873e53948d78b794f0790e48c36aed6e880f557427b2fc06db5e1e2e1d7e661ac482d18e528d7295ef7437295ff1a72d402771713f16876dd050ae5b7ad53ccb90855c93956648358adfd966422f52498732d68d1d7fbef10d78034ab8dcb6f0fcf885cc2b2ea2c3e6ac86609ea058a9da8cc63531dc915414df568b09482ddac1954dec7eb714f6ff7d44cd5b86f6bd115810930637c01d0f6013bc9740fa2c633ba89";
    const B_SECRET: &str = "e487cb59d31ac550471e81f00f6928e01dda08e974a004f49e61f5d105284d20";
    const A_PUB: &str = "fab6f5d2615d1e323512e7991cc37443f487da604ca8c9230fcb04e541dce6280b27ca4680b0374f179dc3bdc7553fe62459798c701ad864a91390a28c93b644adbf9c00745b942b79f9012a21b9b78782319d83a1f8362866fbd6f46bfc0ddb2e1ab6e4b45a9906b82e37f05d6f97f6a3eb6e182079759c4f6847837b62321ac1b4fa68641fcb4bb98dd697a0c73641385f4bab25b793584cc39fc8d48d4bd867a9a3c10f8ea12170268e34fe3bbe6ff89998d60da2f3e4283cbec1393d52af724a57230c604e9fbce583d7613e6bffd67596ad121a8707eec46944957033686a155f644d5c5863b48f61bdbf19a53eab6dad0a186b8c152e5f5d8cad4b0ef8aa4ea5008834c3cd342e5e0f167ad04592cd8bd279639398ef9e114dfaaab919e14e850989224ddd98576d79385d2210902e9f9b1f2d86cfa47ee244635465f71058421a0184be51dd10cc9d079e6f1604e7aa9b7cf7883c7d4ce12b06ebe16081e23f27a231d18432d7d1bb55c28ae21ffcf005f57528d15a88881bb3bbb7fe";
    const B_PUB: &str = "40f57088a482d4c7733384fe0d301fddca9080ad7d4f6fdf09a01006c3cb6d562e41639ae8fa21de3b5dba7585b275589bdb279863c562807b2b99083cd1429cdbe89e25bfbd7e3cad3173b2e3c5a0b174da6d5391e6a06e465f037a4006254839a56bf76da84b1c94e0ae208576156fe5c140a4ba4ffc9e38c3b07b88845fc6f7ddda93381fe0ca6084c4cd2d336e5451c464ccb6ec65e7d16e548a273e826284af2559b6264274215960fff47bdd63d3aff064d6137af769661c9d4fee47382603c88eaa0980581d07758461b777e4356dda5835198b51feea308d70f75450b71675c08c7d8302fd7539dd1ff2a11cb4258aa70d234436aa42b6a0615f3f915d55cc3b966b2716b36e4d1a06ce5e5d2ea3bee5a1270e8751da45b60b997b0ffdb0f9962fee4f03bee780ba0a845b1d9271421783ae6601a61ea2e342e4f2e8bc935a409ead19f221bd1b74e2964dd19fc845f60efc09338b60b6b256d8cac889cca306cc370a0b18c8b886e95da0af5235fef4393020d2b7f3056904759042";
    const U: &str =
        "03ae5f3c3fa9eff1a50d7dbb8d2f60a1ea66ea712d50ae976ee34641a1cd0e51c4683da383e8595d6cb56a15d5fbc7543e07fbddd316217e01a391a18ef06dff";
    const S: &str = "f1036fecd017c8239c0d5af7e0fcf0d408b009e36411618a60b23aabbfc383397268231214baacdc94ca1c53f442fb51c1b027c318ae238e16414d60d1881b66486ade10ed02ba33d098f6ce9bcf1bb0c46ca2c47f2f174c59a9c61e2560899b83ef61131e6fb30b714f4e43b735c9fe6080477c1b83e4093e4d456b9bca492cf9339d45bc42e67ce6c02c243e49f5da42a869ec855780e84207b8a1ea6501c478aac0dfd3d22614f531a00d826b7954ae8b14a985a429315e6dd3664cf47181496a94329cde8005cae63c2f9ca4969bfe84001924037c446559bdbb9db9d4dd142fbcd75eef2e162c843065d99e8f05762c4db7abd9db203d41ac85a58c05bd4e2dbf822a934523d54e0653d376ce8b56dcb4527dddc1b994dc7509463a7468d7f02b1beb1685714ce1dd1e71808a137f788847b7c6b7bfa1364474b3b7e89478954f6a8e68d45b85a88e4ebfec13368ec0891c3bc86cf50097880178d86135e728723458538858d715b7b247406222c1019f53603f016952d497100858824c";
    const K: &str =
        "5cbc219db052138ee1148c71cd4498963d682549ce91ca24f098468f06015beb6af245c2093f98c3651bca83ab8cab2b580bbf02184fefdf26142f73df95ac50";
    const M1: &str =
        "5f7c14ab57ed0e94fd1d78c6b4dd09ed7e340b7e05d419a9fd760f6b35e523d1310777a1ae1d2826f596f3a85116cc457c7c964d4f44ded5559da818c88b617f";
    const M2: &str =
        "2fa0e81f5cb73b88fa0964270f321dd641f2227a5d805c40f1bfe96aaf6a19ffce8e23287965a39eab9d5a02215f89e128177ed2c4f103e655a045531bcbf7ad";

    fn hx(s: &str) -> Vec<u8> {
        hex::decode(s.replace(' ', "")).unwrap()
    }

    #[test]
    fn the_specifications_vectors() {
        let (user, password) = (b"alice".as_slice(), b"password123".as_slice());
        let salt = hx(SALT);
        // The accessory's side.
        let g = BigUint::from(G);
        assert_eq!(pad(&g.modpow(&x(&salt, user, password), &n())), hx(V), "v");
        let b = BigUint::from_bytes_be(&hx(B_SECRET));
        let v = BigUint::from_bytes_be(&hx(V));
        let b_pub = (k() * &v + g.modpow(&b, &n())) % n();
        assert_eq!(pad(&b_pub), hx(B_PUB), "B");
        // The controller's side, with the vectors' secret.
        let (a_pub, proof) = client_with(user, password, &salt, &hx(B_PUB), &hx(A_SECRET)).unwrap();
        assert_eq!(pad(&a_pub), hx(A_PUB), "A");
        assert_eq!(h(&[&pad(&a_pub), &pad(&b_pub)]).to_vec(), hx(U), "u");
        let s = BigUint::from_bytes_be(&hx(S));
        assert_eq!(h(&[&s.to_bytes_be()]).to_vec(), hx(K), "K from S");
        assert_eq!(proof.key.to_vec(), hx(K), "K");
        assert_eq!(proof.proof.to_vec(), hx(M1), "M1");
        assert_eq!(proof.expected.to_vec(), hx(M2), "M2");
    }

    #[test]
    fn a_client_and_a_server_agree_and_a_wrong_code_fails() {
        let mut seed = 1u8;
        let mut random = |buf: &mut [u8]| {
            for b in buf.iter_mut() {
                seed = seed.wrapping_mul(31).wrapping_add(7);
                *b = seed;
            }
        };
        let mut b = [0u8; 32];
        random(&mut b);
        let server = Server::new(b"123-45-678", &[9u8; 16], &b);
        let ok = client(b"123-45-678", server.salt(), &server.public(), &mut random).unwrap();
        assert_eq!(ok.public.len(), N_LEN);
        assert_ne!(ok.key[0], 0);
        let check = server.verify(&ok.public, &ok.proof);
        let (m2, key) = check.verified.expect("the right code verifies");
        assert_eq!(m2, ok.expected);
        assert_eq!(key, ok.key);
        let wrong = client(b"123-45-679", server.salt(), &server.public(), &mut random).unwrap();
        assert!(server.verify(&wrong.public, &wrong.proof).verified.is_none());
        // A zero public key is refused on both sides.
        assert_eq!(
            client(b"123-45-678", server.salt(), &[0u8; N_LEN], &mut random).err(),
            Some(SrpError::BadPublicKey)
        );
        assert!(server.verify(&pad(&n()), &ok.proof).verified.is_none());
    }
}
