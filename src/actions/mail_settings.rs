use laravel::model::{create, update};
use laravel::validation::invalid;

use crate::actions::logs::{self, Event};
use crate::config::mail::{Encryption, Smtp};
use crate::models::{MailConfig, MailProvider, MailSettings, MailgunRegion};

/// Everything an admin chooses about outgoing mail.
pub struct MailChoices {
    pub from_address: String,
    pub from_name: String,
    pub reply_to: Option<String>,
    pub provider: MailProvider,
    pub delivery: Delivery,
}

/// How the provider is reached. Which fields count depends on the provider.
#[derive(Default)]
pub struct Delivery {
    pub host: Option<String>,
    pub port: Option<u16>,
    pub encryption: Option<Encryption>,
    pub username: Option<String>,
    /// `None` keeps the stored password or API key, so a secret need not be typed again to change something else.
    pub password: Option<String>,
    pub api_key: Option<String>,
    pub domain: Option<String>,
    pub region: Option<MailgunRegion>,
}

/// Whether email leaves this installation. The `log` mailer only writes it to the log, so it does not count.
pub async fn is_configured() -> laravel::Result<bool> {
    Ok(MailSettings::current().await?.is_some() || laravel::config().mail.default != "log")
}

/// Stores the choices, which from then on win over the mail settings in `.env`.
pub async fn save(choices: MailChoices) -> laravel::Result<MailSettings> {
    let stored = MailSettings::current().await?;
    let config = choices
        .delivery
        .config(choices.provider, stored.as_ref().map(|settings| &*settings.config))?;

    let settings = match stored {
        Some(mut settings) => {
            update!(settings {
                from_address: choices.from_address,
                from_name: choices.from_name,
                reply_to: choices.reply_to,
                config,
            })
            .await?;

            settings
        }
        None => {
            create!(MailSettings {
                from_address: choices.from_address,
                from_name: choices.from_name,
                reply_to: choices.reply_to,
                config,
            })
            .await?
        }
    };
    logs::record(Event::MailSettingsUpdated).await?;

    Ok(settings)
}

/// Removes the stored settings, so mail follows `.env` again.
pub async fn forget() -> laravel::Result<()> {
    MailSettings::query().delete().await?;
    logs::record(Event::MailSettingsRemoved).await?;

    Ok(())
}

impl Delivery {
    fn config(self, provider: MailProvider, stored: Option<&MailConfig>) -> laravel::Result<MailConfig> {
        let stored = stored.filter(|stored| stored.provider() == provider);

        let config = match provider {
            MailProvider::Smtp => {
                let Some(host) = self.host else {
                    invalid!(host => "The host field is required.");
                };
                let encryption = self.encryption.unwrap_or(Encryption::StartTls);
                let port = self.port.unwrap_or_else(|| Smtp::default_port(encryption));
                let password = match (&self.username, self.password, stored) {
                    (None, _, _) => None,
                    (Some(username), None, Some(MailConfig::Smtp { password, .. })) => {
                        // Otherwise pointing the form at another server would hand it a password nobody typed.
                        if password.is_some() && !stored.is_some_and(|stored| stored.logs_in_to(&host, port, username))
                        {
                            invalid!(password => "Enter the password again when the server or username changes.");
                        }

                        password.clone()
                    }
                    (Some(_), password, _) => password,
                };

                MailConfig::Smtp {
                    host,
                    port,
                    encryption,
                    username: self.username,
                    password,
                }
            }
            MailProvider::Resend => MailConfig::Resend {
                key: required_key(self.api_key, stored)?,
            },
            MailProvider::Postmark => MailConfig::Postmark {
                token: required_key(self.api_key, stored)?,
            },
            MailProvider::Mailersend => MailConfig::MailerSend {
                key: required_key(self.api_key, stored)?,
            },
            MailProvider::Mailgun => {
                let Some(domain) = self.domain else {
                    invalid!(domain => "The sending domain field is required.");
                };

                MailConfig::Mailgun {
                    key: required_key(self.api_key, stored)?,
                    domain,
                    region: self.region.unwrap_or(MailgunRegion::Us),
                }
            }
            MailProvider::Shipmail => MailConfig::Shipmail {
                key: required_key(self.api_key, stored)?,
            },
            MailProvider::Log => invalid!(provider => "Only MAIL_MAILER in .env can send mail to the log."),
        };

        Ok(config)
    }
}

fn required_key(entered: Option<String>, stored: Option<&MailConfig>) -> laravel::Result<String> {
    let stored = stored.and_then(|stored| match stored {
        MailConfig::Resend { key }
        | MailConfig::MailerSend { key }
        | MailConfig::Mailgun { key, .. }
        | MailConfig::Shipmail { key } => Some(key),
        MailConfig::Postmark { token } => Some(token),
        MailConfig::Smtp { .. } => None,
    });

    match entered.or_else(|| stored.cloned()) {
        Some(key) => Ok(key),
        None => invalid!(api_key => "The API key field is required."),
    }
}
