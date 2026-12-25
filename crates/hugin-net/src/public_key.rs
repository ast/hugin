use crate::{Fingerprint, NetError};
use base64::Engine;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use rustls_pki_types::CertificateDer;
use sha2::{Digest, Sha256};
use std::str::FromStr;

const KIND: &str = "ed25519";

/// How an Ed25519 key stands in a certificate: the SubjectPublicKeyInfo is
/// these bytes and then the key.
const SPKI_PREFIX: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];

/// The public half of an engine's or a client's key: who it is, to the
/// other end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PublicKey(pub [u8; 32]);

impl PublicKey {
    /// As it is written in files: `ed25519 BASE64`.
    pub fn to_text(&self) -> String {
        format!("{KIND} {}", STANDARD_NO_PAD.encode(self.0))
    }

    pub fn fingerprint(&self) -> Fingerprint {
        Fingerprint(Sha256::digest(self.0).into())
    }

    /// The key a certificate was made for. Nothing else in the certificate
    /// is looked at: names and dates mean nothing between two ends that
    /// know each other by key.
    pub fn from_certificate(der: &[u8]) -> Result<PublicKey, NetError> {
        let der = CertificateDer::from(der);
        let certificate = webpki::EndEntityCert::try_from(&der)
            .map_err(|err| NetError::BadCertificate(err.to_string()))?;
        let spki = certificate.subject_public_key_info();
        let spki: &[u8] = spki.as_ref();
        // With or without the outer SEQUENCE header, as the parser gives it.
        let key = spki
            .strip_prefix(&SPKI_PREFIX[..])
            .or_else(|| spki.strip_prefix(&SPKI_PREFIX[2..]))
            .and_then(|key| <[u8; 32]>::try_from(key).ok())
            .ok_or_else(|| NetError::BadCertificate("its key is of another kind".into()))?;
        Ok(PublicKey(key))
    }
}

impl FromStr for PublicKey {
    type Err = NetError;

    fn from_str(text: &str) -> Result<PublicKey, NetError> {
        let bad = || NetError::BadPublicKey(format!("'{text}' is not '{KIND} BASE64'"));
        let (kind, encoded) = text.trim().split_once(' ').ok_or_else(bad)?;
        if kind != KIND {
            return Err(bad());
        }
        let bytes = STANDARD_NO_PAD
            .decode(encoded.trim().trim_end_matches('='))
            .map_err(|_| bad())?;
        Ok(PublicKey(<[u8; 32]>::try_from(bytes).map_err(|_| bad())?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_goes_round() {
        let key = PublicKey([7; 32]);
        let text = key.to_text();
        assert_eq!(text, "ed25519 BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc");
        assert_eq!(text.parse::<PublicKey>().unwrap(), key);
    }

    #[test]
    fn junk_is_refused() {
        for bad in [
            "",
            "ed25519",
            "rsa AAAA",
            "ed25519 !!!",
            "ed25519 BwcH",
            "BwcHBwcH",
        ] {
            assert!(bad.parse::<PublicKey>().is_err(), "{bad}");
        }
    }

    #[test]
    fn a_fingerprint_is_stable_text() {
        assert_eq!(
            PublicKey([0; 32]).fingerprint().to_string(),
            "SHA256:Zmh6rfhivXdsj8GLjp+OIAiXFIVu4jOzkCpZHQ1fKSU"
        );
    }

    #[test]
    fn a_certificate_that_is_none_is_refused() {
        assert!(PublicKey::from_certificate(b"not a certificate").is_err());
    }
}
