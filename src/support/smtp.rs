use std::io;
use std::time::Duration;

use laravel::mail::{Email, SentMessage, Transport};
use lettre::address::Envelope;
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::transport::smtp::{self, AsyncSmtpTransport};
use lettre::{Address, AsyncTransport, Tokio1Executor};

use crate::config::mail::{Encryption, Smtp};

/// Alert jobs time out after 30 seconds, so a stalled server should fail well before that...
const TIMEOUT: Duration = Duration::from_secs(10);

/// Sends email through an SMTP server, reusing pooled connections between sends.
pub struct SmtpTransport {
    client: Option<AsyncSmtpTransport<Tokio1Executor>>,
    server: String,
    encryption: Encryption,
    origin: Origin,
}

/// Where the server's details were entered, so a failure points at the place to fix them.
#[derive(Clone, Copy)]
enum Origin {
    Env,
    App,
}

impl SmtpTransport {
    /// The server that `MAIL_HOST` and the other `MAIL_*` variables describe.
    pub fn new(smtp: &Smtp) -> laravel::Result<Self> {
        Self::connecting_to(
            &smtp.host,
            smtp.port(),
            smtp.encryption(),
            smtp.username.as_deref(),
            smtp.password.as_deref(),
            Origin::Env,
        )
    }

    /// The server an admin entered in the mail settings.
    pub fn from_settings(
        host: &str,
        port: u16,
        encryption: Encryption,
        username: Option<&str>,
        password: Option<&str>,
    ) -> laravel::Result<Self> {
        Self::connecting_to(host, port, encryption, username, password, Origin::App)
    }

    fn connecting_to(
        host: &str,
        port: u16,
        encryption: Encryption,
        username: Option<&str>,
        password: Option<&str>,
        origin: Origin,
    ) -> laravel::Result<Self> {
        let tls = match encryption {
            Encryption::Tls => Tls::Wrapper(tls_parameters(host, origin)?),
            Encryption::StartTls => Tls::Required(tls_parameters(host, origin)?),
            Encryption::Plaintext => Tls::None,
        };

        let mut client = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)
            .port(port)
            .tls(tls)
            .timeout(Some(TIMEOUT));
        if let Some(username) = username {
            client = client.credentials(Credentials::new(
                username.to_owned(),
                password.unwrap_or_default().to_owned(),
            ));
        }

        Ok(Self {
            client: Some(client.build()),
            server: format!("{host}:{port}"),
            encryption,
            origin,
        })
    }

    fn failure(&self, error: smtp::Error) -> laravel::Error {
        let server = &self.server;
        let encryption = self.encryption;
        let reply = error.status().map(|code| code.to_string());
        let (credentials, encryption_setting, address) = match self.origin {
            Origin::Env => (
                "MAIL_USERNAME and MAIL_PASSWORD",
                format!("MAIL_ENCRYPTION={encryption}"),
                "MAIL_HOST and MAIL_PORT",
            ),
            Origin::App => (
                "the username and password in the mail settings",
                format!("encryption `{encryption}` in the mail settings"),
                "the host and port in the mail settings",
            ),
        };
        let hint = match reply.as_deref() {
            Some("530") => format!("the SMTP server {server} requires authentication; set {credentials}"),
            Some("534" | "535") => format!("the SMTP server {server} rejected the credentials; check {credentials}"),
            _ if is_tls_failure(&error) => format!(
                "couldn't establish TLS with the SMTP server {server} ({encryption_setting}); \
                 use `tls` for implicit TLS, usually on port 465, or `starttls`, usually on port 587"
            ),
            _ if error.is_timeout() => format!("the SMTP server {server} didn't respond in time"),
            _ if io_error(&error).is_some_and(|io| io.kind() == io::ErrorKind::ConnectionRefused) => {
                format!("the SMTP server {server} refused the connection; check {address}")
            }
            _ => format!("the SMTP server {server} didn't accept the email"),
        };

        laravel::Error::new(500, error).context(hint)
    }
}

impl Drop for SmtpTransport {
    fn drop(&mut self) {
        // lettre closes its pooled connections on a Tokio task, which panics once the process has left its
        // runtime at shutdown. The sockets close with the process anyway...
        if tokio::runtime::Handle::try_current().is_err() {
            std::mem::forget(self.client.take());
        }
    }
}

impl Transport for SmtpTransport {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        let envelope = envelope(email)?;
        let mime = email.to_mime().await?;

        let client = self
            .client
            .as_ref()
            .expect("the SMTP client lives as long as its transport");
        let response = client
            .send_raw(&envelope, &mime)
            .await
            .map_err(|error| self.failure(error))?;

        Ok(response
            .first_line()
            .map_or_else(SentMessage::default, SentMessage::new))
    }
}

/// The SMTP envelope: the sender, and every recipient including Bcc, which the MIME headers leave out.
pub fn envelope(email: &Email) -> laravel::Result<Envelope> {
    let address = |address: &laravel::mail::Address| {
        address
            .email()
            .parse::<Address>()
            .map_err(|error| laravel::Error::new(500, error).context(format!("invalid address `{}`", address.email())))
    };

    let recipients = email
        .to()
        .iter()
        .chain(email.cc())
        .chain(email.bcc())
        .map(address)
        .collect::<laravel::Result<Vec<_>>>()?;

    Envelope::new(Some(address(email.from())?), recipients)
        .map_err(|error| laravel::Error::new(500, error).context("the email has no recipients"))
}

fn tls_parameters(host: &str, origin: Origin) -> laravel::Result<TlsParameters> {
    let setting = match origin {
        Origin::Env => "MAIL_HOST",
        Origin::App => "host",
    };

    TlsParameters::new(host.to_owned())
        .map_err(|error| laravel::Error::new(500, error).context(format!("invalid {setting} `{host}` for TLS")))
}

fn is_tls_failure(error: &smtp::Error) -> bool {
    error.is_tls()
        || io_error(error)
            .and_then(io::Error::get_ref)
            .is_some_and(|inner| inner.is::<rustls::Error>())
}

fn io_error(error: &smtp::Error) -> Option<&io::Error> {
    let mut source = std::error::Error::source(error);
    while let Some(error) = source {
        if let Some(io) = error.downcast_ref::<io::Error>() {
            return Some(io);
        }
        source = error.source();
    }

    None
}
