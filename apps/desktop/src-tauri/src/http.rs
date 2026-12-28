/// Match the updater plugin's TLS provider even when a client is created
/// before the first update check. A concurrent installer keeps its provider.
pub(crate) fn client_builder() -> reqwest::ClientBuilder {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
    reqwest::Client::builder()
}
