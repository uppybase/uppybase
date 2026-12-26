use std::sync::Arc;
use std::time::Instant;

use laravel::axum::http::Uri;
use laravel::time::Timestamp;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use tokio::net::{TcpStream, lookup_host};
use tokio_rustls::TlsConnector;

/// How long each step of reaching a host took, and what its certificate says.
///
/// The HTTP client keeps connections open between checks and does not time its steps, so these are
/// measured on a connection of their own, opened alongside the request.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Connection {
    pub dns_ms: Option<i32>,
    pub connect_ms: Option<i32>,
    /// `None` over plain HTTP, and when the handshake fails, such as on a self-signed certificate.
    pub tls_ms: Option<i32>,
    pub certificate_expires_at: Option<Timestamp>,
}

/// Times a fresh connection to the URL's host. A step that fails leaves itself and the later ones empty;
/// whether the check passes is up to the request, never to this.
pub async fn measure(url: &str) -> Connection {
    let mut connection = Connection::default();

    let Ok(uri) = url.parse::<Uri>() else {
        return connection;
    };
    let is_https = uri.scheme_str() == Some("https");
    let Some(host) = uri.host() else {
        return connection;
    };
    let port = uri.port_u16().unwrap_or(if is_https { 443 } else { 80 });

    let started = Instant::now();
    let Some(address) = lookup_host((host, port)).await.ok().and_then(|mut found| found.next()) else {
        return connection;
    };
    connection.dns_ms = elapsed_ms(started);

    let started = Instant::now();
    let Ok(stream) = TcpStream::connect(address).await else {
        return connection;
    };
    connection.connect_ms = elapsed_ms(started);

    if is_https {
        let started = Instant::now();

        if let Ok(expires_at) = handshake(host, stream).await {
            connection.tls_ms = elapsed_ms(started);
            connection.certificate_expires_at = Timestamp::from_second(expires_at).ok();
        }
    }

    connection
}

/// When the certificate a host presents runs out, in Unix seconds.
pub async fn certificate_expiry(host: &str, port: u16) -> Result<i64, String> {
    let stream = TcpStream::connect((host, port))
        .await
        .map_err(|error| error.to_string())?;

    handshake(host, stream).await
}

async fn handshake(host: &str, stream: TcpStream) -> Result<i64, String> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());

    let config = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|error| error.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();

    let server_name = ServerName::try_from(host.to_owned()).map_err(|error| error.to_string())?;
    let stream = TlsConnector::from(Arc::new(config))
        .connect(server_name, stream)
        .await
        .map_err(|error| error.to_string())?;

    let (_, session) = stream.get_ref();
    let leaf = session
        .peer_certificates()
        .and_then(|chain| chain.first())
        .ok_or("No certificate presented")?;

    let (_, certificate) = x509_parser::parse_x509_certificate(leaf.as_ref()).map_err(|error| error.to_string())?;

    Ok(certificate.validity().not_after.timestamp())
}

fn elapsed_ms(started: Instant) -> Option<i32> {
    i32::try_from(started.elapsed().as_millis()).ok()
}
