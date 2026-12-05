use std::sync::{Arc, Mutex};

use laravel::config::Config;
use laravel::config::mail::{MailerConfig, Resend};
use laravel::mail::{Address, Email, MailerDefinition, SentMessage, Transport};

use crate::config::mail::Smtp;
use crate::models::{MailConfig, MailSettings};
use crate::support::mail_providers::{MailerSendTransport, MailgunTransport, PostmarkTransport, ResendTransport};
use crate::support::smtp::SmtpTransport;

/// Sends through the provider in the stored mail settings, and through the mailer `.env` describes when there are
/// none.
///
/// The framework builds its mailers once, at startup. Reading the settings on each send instead lets a change made in
/// the app reach the worker, a separate process, with its next email.
pub struct ConfigurableTransport {
    env: EnvTransport,
    /// The pooled connection to the stored SMTP server, kept until that server's settings change.
    smtp: Mutex<Option<(MailConfig, Arc<SmtpTransport>)>>,
}

enum EnvTransport {
    Log,
    Smtp(SmtpTransport),
    Resend(ResendTransport),
}

impl ConfigurableTransport {
    /// Stands in for one of the mailers `MAIL_MAILER` can name, and sends as that mailer did when nothing is stored.
    pub fn for_mailer(config: &Config, mailer: &MailerDefinition) -> laravel::Result<Self> {
        let env = match mailer.config() {
            MailerConfig::Log => EnvTransport::Log,
            MailerConfig::Resend(resend) => EnvTransport::Resend(ResendTransport::new(resend.clone())),
            _ => EnvTransport::Smtp(SmtpTransport::new(config.section::<Smtp>())?),
        };

        Ok(Self {
            env,
            smtp: Mutex::default(),
        })
    }

    fn stored_smtp(&self, config: &MailConfig) -> laravel::Result<Arc<SmtpTransport>> {
        let MailConfig::Smtp {
            host,
            port,
            encryption,
            username,
            password,
        } = config
        else {
            unreachable!("only an SMTP configuration asks for an SMTP transport");
        };

        let mut pooled = self.smtp.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((current, transport)) = &*pooled
            && current == config
        {
            return Ok(Arc::clone(transport));
        }

        let transport = Arc::new(SmtpTransport::from_settings(
            host,
            *port,
            *encryption,
            username.as_deref(),
            password.as_deref(),
        )?);
        *pooled = Some((config.clone(), Arc::clone(&transport)));

        Ok(transport)
    }
}

impl Transport for ConfigurableTransport {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        let Some(settings) = MailSettings::current().await? else {
            return match &self.env {
                EnvTransport::Log => log(email),
                EnvTransport::Smtp(smtp) => smtp.send(email).await,
                EnvTransport::Resend(resend) => resend.send(email).await,
            };
        };

        match &*settings.config {
            config @ MailConfig::Smtp { .. } => self.stored_smtp(config)?.send(email).await,
            MailConfig::Resend { key } => ResendTransport::new(Resend::new(key)).send(email).await,
            MailConfig::Postmark { token } => PostmarkTransport { token: token.clone() }.send(email).await,
            MailConfig::MailerSend { key } => MailerSendTransport { key: key.clone() }.send(email).await,
            MailConfig::Mailgun { key, domain, region } => {
                MailgunTransport {
                    key: key.clone(),
                    domain: domain.clone(),
                    region: *region,
                }
                .send(email)
                .await
            }
        }
    }
}

// Mirrors the framework's `log` mailer, which a replaced driver can no longer reach...
fn log(email: &Email) -> laravel::Result<SentMessage> {
    let recipients = |addresses: &[Address]| addresses.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");

    tracing::info!(
        target: "laravel::mail",
        id = email.id(),
        from = %email.from(),
        to = recipients(email.to()),
        cc = recipients(email.cc()),
        bcc = recipients(email.bcc()),
        subject = email.subject(),
        attachments = email.attachments().len(),
        text = email.text(),
        "Mail logged",
    );
    if let Some(html) = email.html() {
        tracing::debug!(target: "laravel::mail", id = email.id(), html, "Mail logged HTML");
    }

    Ok(SentMessage::default())
}
