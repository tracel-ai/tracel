use std::sync::Arc;

/// The TLS an HTTP client of the Tracel SDK speaks: the config reqwest builds
/// by default, on the `ring` provider rather than on the process default.
///
/// It offers TLS 1.2 and 1.3, checks certificates with the platform verifier,
/// and offers HTTP/2 then HTTP/1.1 over ALPN. Building one installs no
/// process-level rustls `CryptoProvider`.
pub struct HttpTls {
    config: rustls::ClientConfig,
}

impl HttpTls {
    /// # Errors
    ///
    /// Returns an error when the platform verifier cannot be set up.
    pub fn new() -> Result<Self, rustls::Error> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let verifier = rustls_platform_verifier::Verifier::new(provider.clone())?;
        let mut config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier))
            .with_no_client_auth();
        config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        Ok(Self { config })
    }

    /// The config, as reqwest's `ClientBuilder::tls_backend_preconfigured`
    /// takes it.
    pub fn into_rustls_config(self) -> rustls::ClientConfig {
        self.config
    }
}

#[cfg(test)]
mod tests {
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
}
