// SPDX-License-Identifier: AGPL-3.0-or-later

//! The HTTP client builder every outgoing request starts from.
//!
//! reqwest checks certificates with the operating system's own verifier. On
//! Android that verifier is Java code that has to be built into an app, and
//! without it the first HTTPS request panics. So on Android the client gets a
//! fixed list of authorities instead: the ones Android trusts when the app
//! passed them to [`trust`], or Mozilla's list, compiled in, for a plain
//! program. Other platforms are unchanged.

/// Use this instead of `reqwest::Client::builder()`.
pub fn client_builder() -> reqwest::ClientBuilder {
    let builder = reqwest::Client::builder();
    #[cfg(target_os = "android")]
    let builder = builder.tls_certs_only(android::roots());
    builder
}

#[cfg(target_os = "android")]
pub use android::trust;

#[cfg(target_os = "android")]
mod android {
    use std::sync::{PoisonError, RwLock};

    use reqwest::Certificate;
    use rustls::RootCertStore;
    use rustls::pki_types::CertificateDer;
    use rustls::pki_types::pem::PemObject;

    static ROOTS: RwLock<Vec<Certificate>> = RwLock::new(Vec::new());

    /// Trusts exactly the authorities in `pem`. Ones rustls cannot read are
    /// skipped, because a single bad one would fail every client. With none
    /// left, the compiled-in list stays.
    pub fn trust(pem: &str) {
        let good = CertificateDer::pem_slice_iter(pem.as_bytes())
            .filter_map(Result::ok)
            .filter(|der| RootCertStore::empty().add(der.clone()).is_ok())
            .filter_map(|der| Certificate::from_der(&der).ok())
            .collect();
        *ROOTS.write().unwrap_or_else(PoisonError::into_inner) = good;
    }

    pub(super) fn roots() -> Vec<Certificate> {
        let given = ROOTS.read().unwrap_or_else(PoisonError::into_inner);
        if !given.is_empty() {
            return given.clone();
        }
        webpki_root_certs::TLS_SERVER_ROOT_CERTS
            .iter()
            .filter_map(|der| Certificate::from_der(der).ok())
            .collect()
    }
}
