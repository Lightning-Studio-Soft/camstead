//! TLS to a maker's media servers (Arlo's RTSPS, ADR 0065; Blink's live
//! view, ADR 0066), checked the web's way and never turned off: the chain
//! must lead to one of the roots (the Mozilla roots, `webpki-roots`) and the
//! certificate must name the server. Makers hand out their media servers by
//! IP address (`rtsp://203.0.113.7:443/…`, `immis://203.0.113.7:443/…`),
//! which their certificates don't name: for such a link the certificate
//! must instead name a host in one of the maker's own domains
//! (`*.arlo.com`), checked in full by rustls' web PKI verifier as if the
//! link had named it. A link that names a host must be in those domains too.

use std::sync::Arc;

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, Error, RootCertStore, SignatureScheme};

/// What a maker's media server must show.
#[derive(Debug, Clone)]
pub struct MakerTrust {
    pub roots: Arc<RootCertStore>,
    /// The maker's domains (`arlo.com`): the certificate names a host in one.
    pub domains: Vec<String>,
}

impl MakerTrust {
    /// The web's roots (Mozilla's, the same on every platform: the hub
    /// inside the Android app has no platform verifier) and `domains`.
    pub fn web(domains: &[&str]) -> Self {
        let mut roots = RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        Self {
            roots: Arc::new(roots),
            domains: domains.iter().map(|d| d.to_ascii_lowercase()).collect(),
        }
    }

    /// A client configuration that checks it (TLS 1.2 and 1.3, aws-lc).
    pub fn client_config(&self) -> Result<Arc<rustls::ClientConfig>, String> {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let inner = WebPkiServerVerifier::builder_with_provider(Arc::clone(&self.roots), Arc::clone(&provider))
            .build()
            .map_err(|e| e.to_string())?;
        let verifier = Arc::new(DomainVerifier {
            inner,
            domains: self.domains.clone(),
        });
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_no_client_auth();
        Ok(Arc::new(config))
    }
}

/// The first certificate of a PEM text, as DER (a QA hub reads a fake's
/// authority from a file).
pub fn pem_der(pem: &str) -> Option<CertificateDer<'static>> {
    use base64::Engine as _;
    let body: String = pem
        .lines()
        .skip_while(|l| !l.starts_with("-----BEGIN CERTIFICATE"))
        .skip(1)
        .take_while(|l| !l.starts_with("-----END"))
        .collect();
    let der = base64::engine::general_purpose::STANDARD.decode(body.trim()).ok()?;
    Some(CertificateDer::from(der))
}

/// Whether `host` is `domain` or under it.
pub fn in_domain(host: &str, domain: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host == domain || host.ends_with(&format!(".{domain}"))
}

#[derive(Debug)]
struct DomainVerifier {
    inner: Arc<WebPkiServerVerifier>,
    domains: Vec<String>,
}

impl ServerCertVerifier for DomainVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let not_ours = || Error::InvalidCertificate(rustls::CertificateError::NotValidForName);
        if let ServerName::DnsName(name) = server_name {
            if !self.domains.iter().any(|d| in_domain(name.as_ref(), d)) {
                return Err(not_ours());
            }
            return self.inner.verify_server_cert(end_entity, intermediates, server_name, ocsp, now);
        }
        // An address: a host the certificate names in the maker's domains,
        // checked as if the link had named it (chain, dates, name).
        let mut last = not_ours();
        for name in dns_names(end_entity.as_ref()) {
            let host = match name.strip_prefix("*.") {
                Some(rest) => format!("stream.{rest}"),
                None => name.clone(),
            };
            if !self.domains.iter().any(|d| in_domain(&host, d)) {
                continue;
            }
            let Ok(sn) = ServerName::try_from(host) else { continue };
            match self.inner.verify_server_cert(end_entity, intermediates, &sn, ocsp, now) {
                Ok(v) => return Ok(v),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

/// One DER element at `at`: its tag, where its content starts, and its end.
fn element(der: &[u8], at: usize) -> Option<(u8, usize, usize)> {
    let tag = *der.get(at)?;
    let first = *der.get(at + 1)?;
    let (len, start) = if first < 0x80 {
        (usize::from(first), at + 2)
    } else {
        let n = usize::from(first & 0x7f);
        if n == 0 || n > 4 {
            return None;
        }
        let mut len = 0usize;
        for i in 0..n {
            len = (len << 8) | usize::from(*der.get(at + 2 + i)?);
        }
        (len, at + 2 + n)
    };
    let end = start.checked_add(len)?;
    (end <= der.len()).then_some((tag, start, end))
}

/// The DNS names a certificate's subjectAltName lists (only what's needed
/// to pick the name to check; rustls' verifier then checks it properly).
pub fn dns_names(der: &[u8]) -> Vec<String> {
    // id-ce-subjectAltName, 2.5.29.17.
    const SAN: [u8; 5] = [0x06, 0x03, 0x55, 0x1d, 0x11];
    let mut out = Vec::new();
    let Some(pos) = der.windows(SAN.len()).position(|w| w == SAN) else {
        return out;
    };
    let mut at = pos + SAN.len();
    // An optional `critical` BOOLEAN.
    if let Some((0x01, _, end)) = element(der, at) {
        at = end;
    }
    let Some((0x04, start, _)) = element(der, at) else {
        return out;
    };
    let Some((0x30, mut at, end)) = element(der, start) else {
        return out;
    };
    while at < end {
        let Some((tag, s, e)) = element(der, at) else { break };
        // dNSName, [2] IMPLICIT IA5String.
        if tag == 0x82
            && let Ok(name) = std::str::from_utf8(&der[s..e])
        {
            out.push(name.to_ascii_lowercase());
        }
        at = e;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains_and_names() {
        assert!(in_domain("arlos3-prod-z1.arlo.com", "arlo.com"));
        assert!(in_domain("arlo.com.", "arlo.com"));
        assert!(!in_domain("evilarlo.com", "arlo.com"));
        assert!(!in_domain("arlo.com.evil.net", "arlo.com"));
    }

    #[test]
    fn reads_a_certificates_dns_names() {
        let ck = rcgen::generate_simple_self_signed(vec!["*.Example.test".into(), "127.0.0.1".into(), "a.example.test".into()]).unwrap();
        assert_eq!(dns_names(ck.cert.der().as_ref()), vec!["*.example.test", "a.example.test"]);
        assert!(dns_names(&[0x30, 0x00]).is_empty());
    }
}
