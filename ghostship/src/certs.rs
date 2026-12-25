//! Reading the certificate a device shows on its https ports (S1).
//!
//! Part of the service check, so it needs no word of its own: the check
//! already connected to the port. Here the connection is taken one step
//! further, a TLS hello, only to receive the certificate the device offers.
//! Nothing is sent afterwards and nothing is trusted: the certificate is not
//! checked against any authority (a home device's own certificate would
//! always fail), and only three facts are kept, who it is for, who issued it
//! and when it ends ([`PortCert`]). Both names are free text from the device,
//! cleaned by [`ghostship_proto::services::cert_name`] before they leave.
//!
//! The certificate is read with `x509-parser`, the mature Rust library for it.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use ghostship_proto::services::{PortCert, cert_name};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::WebPkiSupportedAlgorithms;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use x509_parser::x509::X509Name;

/// How long a device has to finish the TLS hello.
const HANDSHAKE_MILLIS: u64 = 2000;

/// Takes every certificate, because the point is to read it, not to trust it.
/// The only thing ever sent over a connection made with it is a fixed
/// question that holds nothing secret ([`ghostship_proto::apps`]).
#[derive(Debug)]
struct TakeAny(WebPkiSupportedAlgorithms);

impl ServerCertVerifier for TakeAny {
    fn verify_server_cert(
        &self,
        _end: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _certificate: &CertificateDer<'_>,
        _signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _certificate: &CertificateDer<'_>,
        _signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_schemes()
    }
}

/// The TLS set-up for reading, made once. It names its own crypto provider,
/// so it works whether or not one was installed for the whole process.
fn config() -> Option<Arc<ClientConfig>> {
    static CONFIG: OnceLock<Option<Arc<ClientConfig>>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let schemes = provider.signature_verification_algorithms;
            let made = ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .ok()?
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(TakeAny(schemes)))
                .with_no_client_auth();
            Some(Arc::new(made))
        })
        .clone()
}

/// A certificate's name as one line: its common name, else its
/// organisation, else all of it.
fn name_of(name: &X509Name<'_>) -> String {
    let said = name
        .iter_common_name()
        .chain(name.iter_organization())
        .find_map(|part| part.as_str().ok().map(str::to_string))
        .unwrap_or_else(|| name.to_string());
    cert_name(&said)
}

/// The certificate in `der`, or `None` when it can't be read or isn't one
/// that [`PortCert::checked`] keeps.
pub fn parse(port: u16, der: &[u8]) -> Option<PortCert> {
    let (_, certificate) = x509_parser::parse_x509_certificate(der).ok()?;
    PortCert {
        port,
        subject: name_of(certificate.subject()),
        issuer: name_of(certificate.issuer()),
        not_after: certificate.validity().not_after.timestamp(),
    }
    .checked()
}

/// A connection taken on to TLS, whatever the certificate, within
/// [`HANDSHAKE_MILLIS`]: for asking an https port which app it is. Never for
/// anything secret, since the other side could be anyone.
pub async fn unchecked(
    stream: tokio::net::TcpStream,
    ip: Ipv4Addr,
) -> Option<tokio_rustls::client::TlsStream<tokio::net::TcpStream>> {
    let connector = tokio_rustls::TlsConnector::from(config()?);
    let name = ServerName::IpAddress(IpAddr::V4(ip).into());
    let limit = Duration::from_millis(HANDSHAKE_MILLIS);
    tokio::time::timeout(limit, connector.connect(name, stream))
        .await
        .ok()?
        .ok()
}

/// The certificate a device offers on a connection already open to `port`,
/// within [`HANDSHAKE_MILLIS`]. The connection is closed after.
pub async fn read(stream: tokio::net::TcpStream, ip: Ipv4Addr, port: u16) -> Option<PortCert> {
    read_within(stream, ip, port, Duration::from_millis(HANDSHAKE_MILLIS)).await
}

/// The organisational unit in the certificate a device offers, for the one
/// port known by it ([`ghostship_proto::apps::asks::by_certificate`]).
/// Nothing is sent after the TLS hello.
pub async fn unit(stream: tokio::net::TcpStream, ip: Ipv4Addr) -> Option<String> {
    let tls = unchecked(stream, ip).await?;
    let (_, connection) = tls.get_ref();
    let first = connection.peer_certificates()?.first()?;
    let (_, certificate) = x509_parser::parse_x509_certificate(first.as_ref()).ok()?;
    certificate
        .subject()
        .iter_organizational_unit()
        .find_map(|part| part.as_str().ok().map(str::to_string))
}

async fn read_within(
    stream: tokio::net::TcpStream,
    ip: Ipv4Addr,
    port: u16,
    limit: Duration,
) -> Option<PortCert> {
    let connector = tokio_rustls::TlsConnector::from(config()?);
    let name = ServerName::IpAddress(IpAddr::V4(ip).into());
    let shaking = connector.connect(name, stream);
    let tls = tokio::time::timeout(limit, shaking).await.ok()?.ok()?;
    let (_, connection) = tls.get_ref();
    let first = connection.peer_certificates()?.first()?;
    parse(port, first.as_ref())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    use tokio::io::AsyncWriteExt;

    /// A made-up certificate for `nas.example.test` (organisation "Made Up
    /// Lab"), ending 2033-01-01 00:00 UTC, and its key. Test only.
    const CERT: &[u8] = include_bytes!("../fixtures/test-cert.der");
    const KEY: &[u8] = include_bytes!("../fixtures/test-key.der");
    const ENDS: i64 = 1_988_150_400;

    #[test]
    fn a_certificate_gives_who_for_who_issued_and_when_it_ends() {
        let found = parse(443, CERT).unwrap();
        assert_eq!(found.port, 443);
        assert_eq!(found.subject, "nas.example.test");
        assert_eq!(found.issuer, "nas.example.test");
        assert_eq!(found.not_after, ENDS);
    }

    #[test]
    fn bytes_that_are_not_a_certificate_give_nothing() {
        assert_eq!(parse(443, b""), None);
        assert_eq!(parse(443, b"HTTP/1.1 400 Bad Request\r\n\r\n"), None);
        assert_eq!(parse(443, &CERT[..CERT.len() / 2]), None);
        // Not a port a certificate is read from.
        assert_eq!(parse(22, CERT), None);
    }

    async fn serve_tls() -> std::net::SocketAddr {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let key = PrivateKeyDer::from(PrivatePkcs8KeyDer::from(KEY.to_vec()));
        let server = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(vec![CertificateDer::from(CERT.to_vec())], key)
            .unwrap();
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server));
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let _ = acceptor.accept(stream).await;
            }
        });
        address
    }

    #[tokio::test]
    async fn the_certificate_is_read_from_a_tls_server_that_nobody_trusts() {
        let address = serve_tls().await;
        let stream = tokio::net::TcpStream::connect(address).await.unwrap();
        let found = read(stream, Ipv4Addr::LOCALHOST, 443).await.unwrap();
        assert_eq!(
            (found.subject.as_str(), found.not_after),
            ("nas.example.test", ENDS)
        );
    }

    #[tokio::test]
    async fn a_port_that_is_not_tls_or_says_nothing_gives_nothing() {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            // The first says plain HTTP back; the second says nothing at all.
            let (mut plain, _) = listener.accept().await.unwrap();
            let _ = plain.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n").await;
            let _ = plain.shutdown().await;
            let (silent, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(5)).await;
            drop(silent);
        });
        let plain = tokio::net::TcpStream::connect(address).await.unwrap();
        assert_eq!(read(plain, Ipv4Addr::LOCALHOST, 443).await, None);
        let silent = tokio::net::TcpStream::connect(address).await.unwrap();
        let limit = Duration::from_millis(150);
        assert_eq!(
            read_within(silent, Ipv4Addr::LOCALHOST, 443, limit).await,
            None
        );
    }
}
