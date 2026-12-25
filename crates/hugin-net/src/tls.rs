//! TLS between two ends that know each other by key and by nothing else.
//!
//! Each end shows a certificate it has signed itself. What is checked is
//! that the other end holds the private key to it (the handshake's
//! signature) and, where a key is expected, that it is that key. Names,
//! dates and authorities play no part.

use crate::{Identity, NetError, PublicKey, Trust};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{DigitallySignedStruct, DistinguishedName, SignatureScheme};
use rustls_pki_types::{CertificateDer, ServerName, UnixTime};
use std::sync::{Arc, Mutex};

/// What both ends ask for in the handshake. The protocol's own version is
/// in the preamble that follows, where a mismatch can be told by number.
const ALPN: &[u8] = b"hugin";

/// The name a client asks for. It means nothing: engines are known by key.
pub(crate) const SERVER_NAME: &str = "hugin";

#[derive(Debug)]
pub(crate) struct KeyVerifier {
    trust: Trust,
    algorithms: WebPkiSupportedAlgorithms,
    /// The key that was shown where another was expected.
    refused: Mutex<Option<PublicKey>>,
}

impl KeyVerifier {
    fn new(trust: Trust, provider: &CryptoProvider) -> KeyVerifier {
        KeyVerifier {
            trust,
            algorithms: provider.signature_verification_algorithms,
            refused: Mutex::new(None),
        }
    }

    pub(crate) fn refused(&self) -> Option<PublicKey> {
        *self.refused.lock().expect("no panic while held")
    }

    fn check(&self, certificate: &CertificateDer<'_>) -> Result<(), rustls::Error> {
        let key = PublicKey::from_certificate(certificate)
            .map_err(|err| rustls::Error::General(err.to_string()))?;
        match self.trust {
            Trust::Pinned(expected) if expected != key => {
                *self.refused.lock().expect("no panic while held") = Some(key);
                Err(rustls::Error::General(
                    "the other end's key is not the one expected".into(),
                ))
            }
            _ => Ok(()),
        }
    }
}

impl ServerCertVerifier for KeyVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        self.check(end_entity)?;
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

impl ClientCertVerifier for KeyVerifier {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        self.check(end_entity)?;
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

fn tls(err: rustls::Error) -> NetError {
    NetError::Tls(err.to_string())
}

/// For a client: shows `identity`, takes an engine by `trust`.
pub(crate) fn client_config(
    identity: &Identity,
    trust: Trust,
) -> Result<(rustls::ClientConfig, Arc<KeyVerifier>), NetError> {
    let provider = provider();
    let verifier = Arc::new(KeyVerifier::new(trust, &provider));
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(tls)?
        .dangerous()
        .with_custom_certificate_verifier(verifier.clone())
        .with_client_auth_cert(vec![identity.certificate()], identity.private_key())
        .map_err(tls)?;
    config.alpn_protocols = vec![ALPN.to_vec()];
    Ok((config, verifier))
}

/// For an engine: shows `identity`, and has every client show a key.
/// Which keys may come in is not decided in the handshake.
pub(crate) fn server_config(identity: &Identity) -> Result<rustls::ServerConfig, NetError> {
    let provider = provider();
    let verifier = Arc::new(KeyVerifier::new(Trust::Any, &provider));
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(tls)?
        .with_client_cert_verifier(verifier)
        .with_single_cert(vec![identity.certificate()], identity.private_key())
        .map_err(tls)?;
    config.alpn_protocols = vec![ALPN.to_vec()];
    Ok(config)
}

/// The key the other end of an established connection proved to hold.
pub(crate) fn peer_key(connection: &quinn::Connection) -> Result<PublicKey, NetError> {
    let certificates = connection
        .peer_identity()
        .and_then(|identity| identity.downcast::<Vec<CertificateDer<'static>>>().ok())
        .ok_or_else(|| NetError::BadCertificate("none was shown".into()))?;
    let certificate = certificates
        .first()
        .ok_or_else(|| NetError::BadCertificate("none was shown".into()))?;
    PublicKey::from_certificate(certificate)
}
