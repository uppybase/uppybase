use laravel::crypt::Encrypted;
use laravel::db;
use laravel::mail::Address;
use laravel::model::{Faker, IntoCreate, create, factory, model};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::config::mail::Encryption;
use crate::mail::Sender;

/// How this installation sends email, once an admin has chosen that in the app. The table holds at most one row;
/// without it, mail follows `.env`.
#[model(table = "mail_settings")]
pub struct MailSettings {
    pub id: Uuid,
    pub from_address: String,
    pub from_name: String,
    /// Where answers go, when that is not the sender.
    pub reply_to: Option<String>,
    /// Holds passwords and API keys, so it is encrypted at rest and never serialized.
    #[serde(skip)]
    pub config: Encrypted<MailConfig>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl MailSettings {
    pub async fn current() -> laravel::Result<Option<Self>> {
        Self::query().first().await
    }

    pub fn sender(&self) -> Sender {
        Sender {
            from: Some(Address::new(&self.from_address).with_name(&self.from_name)),
            reply_to: self.reply_to.as_deref().map(Address::new),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "lowercase")]
pub enum MailProvider {
    Smtp,
    Resend,
    Postmark,
    Mailersend,
    Mailgun,
    Shipmail,
    /// Writes emails to the log instead of sending them. Only `.env` can choose it.
    Log,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, db::Json)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum MailConfig {
    Smtp {
        host: String,
        port: u16,
        encryption: Encryption,
        #[serde(default)]
        username: Option<String>,
        #[serde(default)]
        password: Option<String>,
    },
    Resend {
        key: String,
    },
    Postmark {
        token: String,
    },
    MailerSend {
        key: String,
    },
    Mailgun {
        key: String,
        /// The sending domain as Mailgun knows it, such as `mg.example.com`.
        domain: String,
        region: MailgunRegion,
    },
    Shipmail {
        key: String,
    },
}

impl MailConfig {
    /// Whether this is the SMTP login for `username` on that server, which is what a stored password belongs to.
    pub fn logs_in_to(&self, host: &str, port: u16, username: &str) -> bool {
        matches!(
            self,
            MailConfig::Smtp { host: stored_host, port: stored_port, username: Some(stored_username), .. }
                if stored_host == host && *stored_port == port && stored_username == username
        )
    }

    pub fn provider(&self) -> MailProvider {
        match self {
            MailConfig::Smtp { .. } => MailProvider::Smtp,
            MailConfig::Resend { .. } => MailProvider::Resend,
            MailConfig::Postmark { .. } => MailProvider::Postmark,
            MailConfig::MailerSend { .. } => MailProvider::Mailersend,
            MailConfig::Mailgun { .. } => MailProvider::Mailgun,
            MailConfig::Shipmail { .. } => MailProvider::Shipmail,
        }
    }
}

/// Mailgun keeps EU and US accounts on separate API hosts.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "lowercase")]
pub enum MailgunRegion {
    Us,
    Eu,
}

#[factory(MailSettings)]
pub struct MailSettingsFactory;

impl MailSettingsFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<MailSettings> {
        let config = MailConfig::Postmark {
            token: "pm-token".into(),
        };

        create!(MailSettings {
            from_address: "status@example.com",
            from_name: "Status",
            config,
        })
    }

    pub fn sending_through(self, config: MailConfig) -> Self {
        self.state(move |settings, _| settings.config(config.clone()))
    }
}
