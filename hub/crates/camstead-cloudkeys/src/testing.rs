//! Test patterns for the fakes of the maker drivers (the `testing`
//! feature): ffmpeg's `testsrc2`, never a camera's picture
//! (`tests/fixtures/README.md`), and a tone as G.711, AAC or Opus.

use bytes::Bytes;

use crate::feed::{VideoCodec, nal_type, nals};

const H264: &[u8] = include_bytes!("../tests/fixtures/testsrc2_h264.annexb");
const H265: &[u8] = include_bytes!("../tests/fixtures/testsrc2_h265.annexb");

/// The pattern's frame rate (one keyframe every 10 frames).
pub const FPS: u32 = 10;

/// The built-in pattern's access units (Annex B, 4-byte start codes, no
/// delimiters), 2 s at 10 fps, 320×180.
pub fn pattern(codec: VideoCodec) -> Vec<Bytes> {
    access_units(
        codec,
        match codec {
            VideoCodec::H264 => H264,
            VideoCodec::H265 => H265,
        },
    )
}

/// An Annex B stream (as ffmpeg writes it with `aud=1`) cut into access
/// units at its delimiters, each written with 4-byte start codes.
pub fn access_units(codec: VideoCodec, annexb: &[u8]) -> Vec<Bytes> {
    let aud = match codec {
        VideoCodec::H264 => 9,
        VideoCodec::H265 => 35,
    };
    let mut out: Vec<Vec<u8>> = Vec::new();
    for n in nals(annexb) {
        if nal_type(codec, n) == aud || out.is_empty() {
            out.push(Vec::new());
        }
        if nal_type(codec, n) != aud {
            let au = out.last_mut().expect("one");
            au.extend_from_slice(&[0, 0, 0, 1]);
            au.extend_from_slice(n);
        }
    }
    out.into_iter().filter(|a| !a.is_empty()).map(Bytes::from).collect()
}

/// `ms` of a 1 kHz tone at `rate`, as 16-bit samples (mono).
pub fn tone(rate: u32, ms: u32, start_sample: u64) -> Vec<i16> {
    let n = (rate * ms / 1000) as u64;
    (start_sample..start_sample + n)
        .map(|i| ((i as f64 / f64::from(rate) * 1000.0 * std::f64::consts::TAU).sin() * 8000.0) as i16)
        .collect()
}

/// A fake maker's own certificate authority and a server certificate from
/// it, for the fakes' media servers (Arlo's RTSPS, Blink's live view): the
/// tests and QA hubs trust it in place of the web's roots
/// ([`crate::tls::MakerTrust`]), so the real checks run against it.
pub struct Authority {
    /// The authority's certificate (DER): what a client adds to its roots.
    pub ca: rustls::pki_types::CertificateDer<'static>,
    /// The same, as PEM (the QA hub reads it from a file).
    pub ca_pem: String,
    config: std::sync::Arc<rustls::ServerConfig>,
}

impl Authority {
    /// A new authority and a certificate for `*.<domain>`, `localhost` and
    /// `127.0.0.1` (links name the server by its address, as makers' do:
    /// the name checked is the one in `domain`).
    pub fn new(domain: &str) -> Self {
        use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
        let ca_key = rcgen::KeyPair::generate().expect("a key");
        let mut ca_params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        ca_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        ca_params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "Camstead fake maker authority");
        ca_params.key_usages = vec![rcgen::KeyUsagePurpose::KeyCertSign, rcgen::KeyUsagePurpose::CrlSign];
        let ca = rcgen::CertifiedIssuer::self_signed(ca_params, ca_key).expect("the authority");
        let leaf_key = rcgen::KeyPair::generate().expect("a key");
        let names = vec![format!("*.{domain}"), "localhost".to_string(), "127.0.0.1".to_string()];
        let leaf_params = rcgen::CertificateParams::new(names).expect("params");
        let leaf = leaf_params.signed_by(&leaf_key, &ca).expect("the server's certificate");
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der()));
        let config = rustls::ServerConfig::builder_with_provider(std::sync::Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()
            .expect("TLS versions")
            .with_no_client_auth()
            .with_single_cert(vec![leaf.der().clone(), ca.der().clone()], key)
            .expect("the certificate");
        Self {
            ca: ca.der().clone(),
            ca_pem: ca.pem(),
            config: std::sync::Arc::new(config),
        }
    }

    /// The server's TLS configuration.
    pub fn server_config(&self) -> std::sync::Arc<rustls::ServerConfig> {
        std::sync::Arc::clone(&self.config)
    }

    /// What a client of the fake trusts: this authority, and `domain`.
    pub fn trust(&self, domain: &str) -> crate::tls::MakerTrust {
        let mut roots = rustls::RootCertStore::empty();
        roots.add(self.ca.clone()).expect("the authority");
        crate::tls::MakerTrust {
            roots: std::sync::Arc::new(roots),
            domains: vec![domain.to_string()],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::is_keyframe;

    #[tokio::test]
    async fn the_maker_trust_takes_the_authoritys_server_by_its_address_and_nothing_else() {
        let a = Authority::new("maker.test");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = a.server_config();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let acceptor = tokio_rustls::TlsAcceptor::from(std::sync::Arc::clone(&server));
                tokio::spawn(async move {
                    let _ = acceptor.accept(tcp).await;
                });
            }
        });
        let connect = |trust: crate::tls::MakerTrust, name: &'static str| async move {
            let tcp = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            let cfg = trust.client_config().unwrap();
            let sn = rustls::pki_types::ServerName::try_from(name).unwrap();
            tokio_rustls::TlsConnector::from(cfg).connect(sn, tcp).await.map(|_| ())
        };
        // By address: the name in the maker's domain is checked.
        assert!(connect(a.trust("maker.test"), "127.0.0.1").await.is_ok());
        // Another maker's domain, the web's roots, a name outside: refused.
        assert!(connect(a.trust("other.test"), "127.0.0.1").await.is_err());
        assert!(connect(crate::tls::MakerTrust::web(&["maker.test"]), "127.0.0.1").await.is_err());
        assert!(connect(a.trust("maker.test"), "localhost").await.is_err());
        // Another authority with the same names: refused.
        let b = Authority::new("maker.test");
        assert!(connect(b.trust("maker.test"), "127.0.0.1").await.is_err());
    }

    #[test]
    fn the_patterns_cut_into_frames_with_a_keyframe_a_second() {
        for codec in [VideoCodec::H264, VideoCodec::H265] {
            let units = pattern(codec);
            assert_eq!(units.len(), 20, "{codec:?}");
            let keys: Vec<usize> = units
                .iter()
                .enumerate()
                .filter(|(_, u)| is_keyframe(codec, u))
                .map(|(i, _)| i)
                .collect();
            assert_eq!(keys, vec![0, 10], "{codec:?}");
            assert_eq!(
                crate::feed::parameter_sets(codec, &units[0]).len(),
                if codec == VideoCodec::H264 { 2 } else { 3 }
            );
            let tracks = crate::feed::Tracks {
                video: codec,
                parameter_sets: crate::feed::parameter_sets(codec, &units[0]),
                audio: None,
            };
            assert_eq!((tracks.picture().0, tracks.picture().1), (320, 180), "{codec:?}");
        }
        assert_eq!(tone(8000, 20, 0).len(), 160);
    }
}
