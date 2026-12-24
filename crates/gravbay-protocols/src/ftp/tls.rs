//! Rustls client configuration with WebPKI roots + TOFU fallback for FTPS.

use std::sync::{Arc, Mutex};

use gravbay_core::{format_sha256_fingerprint, HostKeyStatus, HostKeyStore};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::crypto::{ring as ring_provider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    ClientConfig, DigitallySignedStruct, Error as TlsError, RootCertStore, SignatureScheme,
};
use suppaftp::tokio::AsyncRustlsConnector;
use tokio_rustls::TlsConnector;

/// Shared TOFU outcome written if certificate verification rejects a self-signed cert.
pub type TofuOutcome = Arc<Mutex<Option<HostKeyStatus>>>;

/// Build an [`AsyncRustlsConnector`] that trusts Mozilla WebPKI roots and falls back to TOFU.
pub fn build_connector(
    host: &str,
    port: u16,
    snapshot: HostKeyStore,
) -> (AsyncRustlsConnector, TofuOutcome) {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());

    #[allow(deprecated)]
    let provider = Arc::new(ring_provider::default_provider());
    let webpki =
        WebPkiServerVerifier::builder_with_provider(Arc::new(roots), Arc::clone(&provider))
            .build()
            .ok();
    let outcome: TofuOutcome = Arc::new(Mutex::new(None));
    let verifier = Arc::new(TofuCertVerifier {
        host: host.to_string(),
        port,
        snapshot,
        webpki,
        provider: Arc::clone(&provider),
        outcome: Arc::clone(&outcome),
    });

    let tls_cfg = ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .unwrap_or_else(|_| {
            ClientConfig::builder_with_provider(provider)
                .with_protocol_versions(rustls::DEFAULT_VERSIONS)
                .unwrap_or_else(|_| unreachable!())
        })
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();

    (
        AsyncRustlsConnector::from(TlsConnector::from(Arc::new(tls_cfg))),
        outcome,
    )
}

#[derive(Debug)]
struct TofuCertVerifier {
    host: String,
    port: u16,
    snapshot: HostKeyStore,
    webpki: Option<Arc<WebPkiServerVerifier>>,
    provider: Arc<rustls::crypto::CryptoProvider>,
    outcome: TofuOutcome,
}

impl ServerCertVerifier for TofuCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        if let Some(webpki) = &self.webpki {
            if webpki
                .verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
                .is_ok()
            {
                return Ok(ServerCertVerified::assertion());
            }
        }

        let fp = format_sha256_fingerprint(end_entity.as_ref());
        let status = self.snapshot.verify(&self.host, self.port, &fp);
        if status == HostKeyStatus::Trusted {
            return Ok(ServerCertVerified::assertion());
        }
        if let Ok(mut guard) = self.outcome.lock() {
            *guard = Some(status);
        }
        Err(TlsError::General(
            "certificate not yet trusted by user".to_string(),
        ))
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}
