// SPDX-License-Identifier: AGPL-3.0-or-later

//! Clients on a system without a list of certificate authorities.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Once, OnceLock};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, Error, SignatureScheme};
use rustls_platform_verifier::Verifier;

use crate::NO_AUTHORITIES;

/// Leaves the builder alone when the system has a list, so reqwest reads it.
/// Without one, the client works for http and refuses https.
pub(super) fn allow(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    // Reading the list takes a few milliseconds and reqwest reads it again.
    static FOUND: AtomicBool = AtomicBool::new(false);
    if FOUND.load(Ordering::Relaxed) {
        return builder;
    }
    // The same choice reqwest makes.
    let provider = CryptoProvider::get_default()
        .cloned()
        .unwrap_or_else(|| Arc::new(rustls::crypto::aws_lc_rs::default_provider()));
    if Verifier::new(provider.clone()).is_ok() {
        FOUND.store(true, Ordering::Relaxed);
        return builder;
    }
    static SAY: Once = Once::new();
    SAY.call_once(|| tracing::warn!("https does not work: {NO_AUTHORITIES}"));

    let late = LateVerifier {
        provider: provider.clone(),
        found: OnceLock::new(),
    };
    match ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions() {
        Ok(config) => {
            let mut config = config
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(late))
                .with_no_client_auth();
            config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
            builder.tls_backend_preconfigured(config)
        }
        // Building the client reports it.
        Err(_) => builder,
    }
}

/// The system's verifier, looked for again at each connection until there is
/// one: a client can outlive the moment the package gets installed. Until
/// then every certificate is refused.
#[derive(Debug)]
struct LateVerifier {
    provider: Arc<CryptoProvider>,
    found: OnceLock<Verifier>,
}

impl LateVerifier {
    fn system(&self) -> Result<&Verifier, Error> {
        if let Some(found) = self.found.get() {
            return Ok(found);
        }
        let new = Verifier::new(self.provider.clone())
            .map_err(|_| Error::General(NO_AUTHORITIES.into()))?;
        Ok(self.found.get_or_init(|| new))
    }
}

impl ServerCertVerifier for LateVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        self.system()?.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        )
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls12_signature(message, cert, dss, algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, cert, dss, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}
