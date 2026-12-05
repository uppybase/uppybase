use std::sync::{Arc, Mutex};

use app::config::mail::{Encryption, Smtp};
use app::support::smtp::{self, SmtpTransport};
use laravel::config::Env;
use laravel::mail::{self, Attachment, Email, Message, Transport};
use laravel::testing::prelude::*;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

fn smtp(vars: &[(&str, &str)]) -> Smtp {
    Smtp::from_env(&vars.iter().copied().collect::<Env>())
}

#[laravel::test]
async fn smtp_defaults_to_starttls_on_the_submission_port(_app: Application) {
    let smtp = smtp(&[]);

    assert_eq!(smtp.host, "127.0.0.1");
    assert_eq!(smtp.encryption(), Encryption::StartTls);
    assert_eq!(smtp.port(), 587);
    assert_eq!(smtp.username, None);
}

#[laravel::test]
async fn the_port_follows_the_encryption(_app: Application) {
    assert_eq!(smtp(&[("MAIL_ENCRYPTION", "tls")]).port(), 465);
    assert_eq!(smtp(&[("MAIL_ENCRYPTION", "SSL")]).port(), 465);
    assert_eq!(smtp(&[("MAIL_ENCRYPTION", "none")]).port(), 25);
    assert_eq!(smtp(&[("MAIL_ENCRYPTION", "null")]).port(), 587);
    assert_eq!(
        smtp(&[("MAIL_ENCRYPTION", "starttls"), ("MAIL_PORT", "2525")]).port(),
        2525
    );
}

#[laravel::test]
async fn port_465_implies_implicit_tls(_app: Application) {
    assert_eq!(smtp(&[("MAIL_PORT", "465")]).encryption(), Encryption::Tls);
    assert_eq!(
        smtp(&[("MAIL_PORT", "465"), ("MAIL_ENCRYPTION", "none")]).encryption(),
        Encryption::Plaintext
    );
}

#[laravel::test]
async fn an_unknown_encryption_is_reported_and_falls_back_to_the_default(_app: Application) {
    let env: Env = [("MAIL_ENCRYPTION", "maybe")].into_iter().collect();

    assert_eq!(Smtp::from_env(&env).encryption(), Encryption::StartTls);
    assert!(env.validate().is_err());
}

fn smtp_mailer() -> Application {
    app::testing::configure()
        .with_env("MAIL_MAILER", "smtp")
        .with_env("MAIL_HOST", "smtp.example.com")
        .with_env("MAIL_USERNAME", "uppy")
        .create()
}

#[laravel::test(app = smtp_mailer)]
async fn the_smtp_mailer_reads_the_mail_environment(app: Application) {
    let smtp = app.config().section::<Smtp>();

    assert_eq!(app.config().mail.default, "smtp");
    assert_eq!(smtp.host, "smtp.example.com");
    assert_eq!(smtp.username.as_deref(), Some("uppy"));
}

#[laravel::test]
async fn the_envelope_includes_every_recipient(_app: Application) -> laravel::Result<()> {
    let email = mail::render(
        Message::new()
            .from("alerts@uppy.test")
            .to("to@uppy.test")
            .cc("cc@uppy.test")
            .bcc("bcc@uppy.test")
            .text("Down"),
    )?;

    let envelope = smtp::envelope(&email)?;
    let recipients: Vec<String> = envelope.to().iter().map(ToString::to_string).collect();

    assert_eq!(
        envelope.from().map(ToString::to_string).as_deref(),
        Some("alerts@uppy.test")
    );
    assert_eq!(recipients, ["to@uppy.test", "cc@uppy.test", "bcc@uppy.test"]);

    Ok(())
}

#[laravel::test]
async fn an_email_is_delivered_over_smtp(_app: Application) -> laravel::Result<()> {
    let server = FakeSmtp::start("235 2.7.0 Authentication successful").await;
    let transport = SmtpTransport::new(&smtp(&[
        ("MAIL_PORT", &server.port.to_string()),
        ("MAIL_ENCRYPTION", "none"),
        ("MAIL_USERNAME", "uppy"),
        ("MAIL_PASSWORD", "secret"),
    ]))?;

    let sent = transport.send(&alert()?).await?;

    let session = server.session();
    assert_eq!(sent.id(), Some("2.0.0 Ok: queued as UPPY42"));
    assert!(session.commands.contains(&"AUTH PLAIN AHVwcHkAc2VjcmV0".to_string()));
    assert!(session.commands.contains(&"MAIL FROM:<alerts@uppy.test>".to_string()));
    for recipient in ["to@uppy.test", "cc@uppy.test", "bcc@uppy.test"] {
        assert!(session.commands.contains(&format!("RCPT TO:<{recipient}>")));
    }
    assert!(session.data.contains("Subject: API is down"));
    assert!(session.data.contains("Reply-To: <ops@uppy.test>"));
    assert!(session.data.contains("X-Uppy-Monitor: api"));
    assert!(session.data.contains("multipart/alternative"));
    assert!(session.data.contains("text/plain"));
    assert!(session.data.contains("<p>API is down</p>"));
    assert!(session.data.contains("filename=\"incident.txt\""));
    assert!(!session.data.contains("bcc@uppy.test"));

    Ok(())
}

#[laravel::test]
async fn rejected_credentials_fail_the_send(_app: Application) -> laravel::Result<()> {
    let server = FakeSmtp::start("535 5.7.8 Authentication credentials invalid").await;
    let transport = SmtpTransport::new(&smtp(&[
        ("MAIL_PORT", &server.port.to_string()),
        ("MAIL_ENCRYPTION", "none"),
        ("MAIL_USERNAME", "uppy"),
        ("MAIL_PASSWORD", "wrong"),
    ]))?;

    let error = transport.send(&alert()?).await.unwrap_err().to_string();

    assert!(error.contains("rejected the credentials"), "{error}");
    assert!(error.contains("Authentication credentials invalid"), "{error}");

    Ok(())
}

#[laravel::test]
async fn failures_of_a_server_from_the_mail_settings_do_not_name_env_variables(
    _app: Application,
) -> laravel::Result<()> {
    let server = FakeSmtp::start("535 5.7.8 Authentication credentials invalid").await;
    let transport = SmtpTransport::from_settings(
        "127.0.0.1",
        server.port,
        Encryption::Plaintext,
        Some("uppy"),
        Some("wrong"),
    )?;

    let error = transport.send(&alert()?).await.unwrap_err().to_string();

    assert!(error.contains("rejected the credentials"), "{error}");
    assert!(error.contains("in the mail settings"), "{error}");
    assert!(!error.contains("MAIL_"), "{error}");

    Ok(())
}

#[laravel::test]
async fn starttls_is_required_when_configured(_app: Application) -> laravel::Result<()> {
    let server = FakeSmtp::start("235 ok").await;
    let transport = SmtpTransport::new(&smtp(&[
        ("MAIL_PORT", &server.port.to_string()),
        ("MAIL_ENCRYPTION", "starttls"),
    ]))?;

    let error = transport.send(&alert()?).await.unwrap_err().to_string();

    assert!(error.contains("STARTTLS"), "{error}");
    assert!(
        server
            .session()
            .commands
            .iter()
            .all(|command| !command.starts_with("MAIL FROM"))
    );

    Ok(())
}

#[laravel::test]
async fn a_failed_tls_handshake_fails_the_send(_app: Application) -> laravel::Result<()> {
    let server = FakeSmtp::start("235 ok").await;
    let transport = SmtpTransport::new(&smtp(&[
        ("MAIL_PORT", &server.port.to_string()),
        ("MAIL_ENCRYPTION", "tls"),
    ]))?;

    let error = transport.send(&alert()?).await.unwrap_err().to_string();

    assert!(error.contains("couldn't establish TLS"), "{error}");

    Ok(())
}

#[laravel::test]
async fn a_refused_connection_fails_the_send(_app: Application) -> laravel::Result<()> {
    let port = TcpListener::bind("127.0.0.1:0").await?.local_addr()?.port();
    let transport = SmtpTransport::new(&smtp(&[("MAIL_PORT", &port.to_string()), ("MAIL_ENCRYPTION", "none")]))?;

    let error = transport.send(&alert()?).await.unwrap_err().to_string();

    assert!(error.contains("refused the connection"), "{error}");

    Ok(())
}

fn herd_mailer() -> Application {
    app::testing::configure()
        .with_env("MAIL_MAILER", "smtp")
        .with_env("MAIL_HOST", "127.0.0.1")
        .with_env("MAIL_PORT", "2525")
        .with_env("MAIL_ENCRYPTION", "none")
        .create()
}

/// Sends through a real SMTP server, such as Laravel Herd's or Mailpit on port 2525. Run it with
/// `cargo test --test smtp -- --ignored`.
#[laravel::test(app = herd_mailer)]
#[ignore = "requires an SMTP server on 127.0.0.1:2525"]
async fn an_email_is_accepted_by_a_local_smtp_server(_app: Application) -> laravel::Result<()> {
    mail::to("alerts@uppybase.test")
        .send(
            Message::new()
                .subject("uppybase SMTP check")
                .text("Sent by the uppybase SMTP transport.")
                .html("<p>Sent by the <strong>uppybase</strong> SMTP transport.</p>"),
        )
        .await?;

    Ok(())
}

fn alert() -> laravel::Result<Email> {
    mail::render(
        Message::new()
            .from("alerts@uppy.test")
            .reply_to("ops@uppy.test")
            .to("to@uppy.test")
            .cc("cc@uppy.test")
            .bcc("bcc@uppy.test")
            .subject("API is down")
            .text("API is down")
            .html("<p>API is down</p>")
            .header("X-Uppy-Monitor", "api")
            .attach(Attachment::from_bytes("timeline", "incident.txt")),
    )
}

#[derive(Clone, Default)]
struct Session {
    commands: Vec<String>,
    data: String,
}

/// A plaintext SMTP server that accepts one connection, advertises AUTH but not STARTTLS, and
/// records what the client sends.
struct FakeSmtp {
    port: u16,
    session: Arc<Mutex<Session>>,
}

impl FakeSmtp {
    async fn start(auth_reply: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let session = Arc::new(Mutex::new(Session::default()));

        let recorded = session.clone();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = stream.into_split();
            let mut lines = BufReader::new(reader).lines();

            writer.write_all(b"220 fake ESMTP\r\n").await.unwrap();
            while let Ok(Some(line)) = lines.next_line().await {
                recorded.lock().unwrap().commands.push(line.clone());

                let reply = match line.split(' ').next().unwrap_or_default().to_ascii_uppercase().as_str() {
                    "EHLO" => "250-fake\r\n250-AUTH PLAIN LOGIN\r\n250 8BITMIME",
                    "AUTH" => auth_reply,
                    "DATA" => {
                        writer.write_all(b"354 go ahead\r\n").await.unwrap();
                        let mut data = String::new();
                        while let Ok(Some(line)) = lines.next_line().await {
                            if line == "." {
                                break;
                            }
                            data.push_str(&line);
                            data.push('\n');
                        }
                        recorded.lock().unwrap().data = data;
                        "250 2.0.0 Ok: queued as UPPY42"
                    }
                    "QUIT" => {
                        writer.write_all(b"221 bye\r\n").await.ok();
                        break;
                    }
                    _ => "250 ok",
                };
                writer.write_all(format!("{reply}\r\n").as_bytes()).await.unwrap();
            }
        });

        Self { port, session }
    }

    fn session(&self) -> Session {
        self.session.lock().unwrap().clone()
    }
}
