// SPDX-License-Identifier: AGPL-3.0-or-later

//! The HTTP client builder every outgoing request starts from.
//!
//! reqwest checks certificates with the operating system's own verifier. On
//! Android that verifier is Java code and has to be handed the app's Java
//! context first, which a plain executable does not have: without it the
//! first HTTPS request panics. So on Android the client trusts Mozilla's
//! root list, compiled in, instead. Other platforms are unchanged.

/// Use this instead of `reqwest::Client::builder()`.
pub fn client_builder() -> reqwest::ClientBuilder {
    let builder = reqwest::Client::builder();
    #[cfg(target_os = "android")]
    let builder = builder.tls_certs_only(
        webpki_root_certs::TLS_SERVER_ROOT_CERTS
            .iter()
            .filter_map(|der| reqwest::Certificate::from_der(der).ok()),
    );
    builder
}
