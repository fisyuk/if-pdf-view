//! Which servers are trusted: the built-in roots are asked first, offline, and only when they
//! refuse, the system's own judgment, which knows the roots of an office. There is no way past
//! both. Inside a Flatpak the system's judgment counts the host's roots too (`trust/flatpak.rs`).

// Every Unix builds it for its tests.
#[cfg(any(target_os = "linux", all(test, unix)))]
mod flatpak;

use std::fmt;
use std::sync::Arc;

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, Error, RootCertStore, SignatureScheme};

/// Makes the system's verifier at the moment it is asked.
pub(crate) type System = Box<dyn Fn() -> Result<Arc<dyn ServerCertVerifier>, Error> + Send + Sync>;




#[allow(deprecated)]
pub(crate) fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// 16 bytes of the TLS provider's secure random source; none when it fails.
pub fn random() -> Option<[u8; 16]> {
    let mut bytes = [0; 16];
    provider().secure_random.fill(&mut bytes).ok()?;
    Some(bytes)
}

/// The verifier of the system this program runs on, made anew each time it is asked. In a Flatpak
/// making it waits for another program: never on a window's thread.
pub(crate) fn system() -> System {
    Box::new(|| {
        #[cfg(target_os = "linux")]
        let verifier = rustls_platform_verifier::Verifier::new_with_extra_roots(
            flatpak::of_this_computer(),
            provider(),
        )?;
        #[cfg(not(target_os = "linux"))]
        let verifier = rustls_platform_verifier::Verifier::new(provider())?;
        Ok(Arc::new(verifier))
    })
}

/// The TLS client that trusts what [`Both`] does.
pub(crate) fn config(system: System) -> Result<Arc<ClientConfig>, Error> {
    let provider = provider();
    let roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let built_in =
        WebPkiServerVerifier::builder_with_provider(Arc::new(roots), Arc::clone(&provider))
            .build()
            .map_err(|error| Error::General(error.to_string()))?;
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Both { built_in, system }))
        .with_no_client_auth();
    Ok(Arc::new(config))
}

struct Both {
    built_in: Arc<WebPkiServerVerifier>,
    system: System,
}

impl fmt::Debug for Both {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Both")
    }
}

impl ServerCertVerifier for Both {
    /// The system's refusal stands only as one of the certificate: a system that cannot judge
    /// leaves the first refusal.
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let first =
            match self
                .built_in
                .verify_server_cert(end_entity, intermediates, name, ocsp, now)
            {
                Ok(verified) => return Ok(verified),
                Err(first) => first,
            };
        let Ok(system) = (self.system)() else {
            return Err(first);
        };
        match system.verify_server_cert(end_entity, intermediates, name, ocsp, now) {
            Err(Error::InvalidCertificate(why)) => Err(Error::InvalidCertificate(why)),
            Err(_) => Err(first),
            Ok(verified) => Ok(verified),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.built_in.verify_tls12_signature(message, cert, signed)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.built_in.verify_tls13_signature(message, cert, signed)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.built_in.supported_verify_schemes()
    }
}
