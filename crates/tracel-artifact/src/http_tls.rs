use std::sync::Arc;

use rustls::RootCertStore;
use rustls_native_certs::CertificateResult;
use rustls_platform_verifier::Verifier;

/// The TLS an HTTP client of the Tracel SDK speaks: the config reqwest builds
/// by default, on the `ring` provider rather than on the process default.
///
/// It offers TLS 1.2 and 1.3, checks certificates with the platform verifier,
/// or against the bundled Mozilla roots on a system that has no CA certificate,
/// and offers HTTP/2 then HTTP/1.1 over ALPN. Building one installs no
/// process-level rustls `CryptoProvider`.
pub struct HttpTls {
    config: rustls::ClientConfig,
}

impl HttpTls {
    /// # Errors
    ///
    /// Returns an error when the platform verifier cannot be set up, as when
    /// the system's CA certificates fail to load.
    pub fn new() -> Result<Self, rustls::Error> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()?;
        let config = match Verifier::new(provider) {
            Ok(verifier) => config
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(verifier)),
            Err(_) if has_no_certificate(&rustls_native_certs::load_native_certs()) => config
                .with_root_certificates(RootCertStore::from_iter(
                    webpki_roots::TLS_SERVER_ROOTS.iter().cloned(),
                )),
            Err(error) => return Err(error),
        };
        let mut config = config.with_no_client_auth();
        config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        Ok(Self { config })
    }

    /// The config, as reqwest's `ClientBuilder::tls_backend_preconfigured`
    /// takes it.
    pub fn into_rustls_config(self) -> rustls::ClientConfig {
        self.config
    }
}

/// A system whose certificates failed to load has some, and does not count as
/// having none.
fn has_no_certificate(system: &CertificateResult) -> bool {
    system.certs.is_empty() && system.errors.is_empty()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use rustls::pki_types::CertificateDer;
    use rustls_native_certs::load_certs_from_paths;

    use super::*;

    #[test]
    fn config_runs_on_ring_and_offers_http2() {
        let config = HttpTls::new().unwrap().into_rustls_config();

        assert_eq!(
            config.crypto_provider().cipher_suites,
            rustls::crypto::ring::default_provider().cipher_suites
        );
        assert_eq!(
            config.alpn_protocols,
            [b"h2".to_vec(), b"http/1.1".to_vec()]
        );
    }

    #[test]
    fn given_no_certificate_location_when_checking_the_system_then_it_has_no_certificate() {
        let system = load_certs_from_paths(None, None);

        assert!(has_no_certificate(&system));
    }

    #[test]
    fn given_an_unreadable_certificate_file_when_checking_the_system_then_it_has_certificates() {
        let system = load_certs_from_paths(Some(Path::new("/does/not/exist.pem")), None);

        assert!(!has_no_certificate(&system));
    }

    #[test]
    fn given_a_loaded_certificate_when_checking_the_system_then_it_has_certificates() {
        let mut system = CertificateResult::default();
        system.certs.push(CertificateDer::from(vec![0]));

        assert!(!has_no_certificate(&system));
    }
}
