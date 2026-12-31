// SPDX-License-Identifier: AGPL-3.0-or-later

//! The HTTP client builder every outgoing request starts from.
//!
//! reqwest checks certificates with the operating system's own verifier. On
//! Android that verifier is Java code that has to be built into an app, and
//! without it the first HTTPS request panics. So on Android the client gets a
//! fixed list of authorities instead: the ones Android trusts when the app
//! passed them to [`trust`], or Mozilla's list, compiled in, for a plain
//! program.
//!
//! On Linux the verifier reads a list of authorities from files. Without that
//! list reqwest refuses to build any client, even one that only uses plain
//! http. There the client gets a verifier that refuses every certificate and
//! says what is missing ([`no_authorities`]).
//!
//! Windows and macOS are unchanged.

use std::error::Error;

#[cfg(all(unix, not(target_os = "android"), not(target_vendor = "apple")))]
mod no_authorities;

/// Use this instead of `reqwest::Client::builder()`.
pub fn client_builder() -> reqwest::ClientBuilder {
    let builder = reqwest::Client::builder();
    #[cfg(target_os = "android")]
    let builder = builder.tls_certs_only(android::roots());
    #[cfg(all(unix, not(target_os = "android"), not(target_vendor = "apple")))]
    let builder = no_authorities::allow(builder);
    builder
}

/// Why https fails on a system without a list of certificate authorities.
/// Reads as a part of a sentence.
pub const NO_AUTHORITIES: &str = "this system has no list of trusted certificate authorities, so https addresses cannot be checked; install the ca-certificates package on the computer that runs RustyTavern and try again";

/// Whether a request failed because the system has no list of authorities.
/// The TLS library's error is only reachable as text, so match on that.
pub fn is_no_authorities(e: &(dyn Error + 'static)) -> bool {
    let mut cause = Some(e);
    while let Some(e) = cause {
        if e.to_string().contains(NO_AUTHORITIES) {
            return true;
        }
        cause = e.source();
    }
    false
}

/// Why a request failed: the innermost cause, which is the part that helps
/// ("connection refused"). It does not name the address, which may hold a
/// secret, unless `e` is the only error there is.
pub fn reason(e: &(dyn Error + 'static)) -> String {
    if is_no_authorities(e) {
        return NO_AUTHORITIES.into();
    }
    let mut cause = e;
    while let Some(next) = cause.source() {
        cause = next;
    }
    cause.to_string()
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
