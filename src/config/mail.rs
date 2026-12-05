use std::fmt;
use std::str::FromStr;

use laravel::config::mail::{Mail, MailerConfig};
use laravel::config::{self, Env, Section};
use laravel::prelude::Enum;
use serde::{Deserialize, Serialize};

#[config::section]
fn mail(env: &Env) -> Mail {
    let mut mail = Mail::from_env(env);

    mail.add_mailer("smtp", MailerConfig::custom("smtp"));

    mail
}

/// The mail server the `smtp` mailer sends through.
#[derive(Debug, Clone, Section)]
pub struct Smtp {
    #[env("MAIL_HOST", default = "127.0.0.1")]
    pub host: String,

    #[env("MAIL_PORT")]
    port: Option<u16>,

    #[env("MAIL_ENCRYPTION")]
    encryption: Option<Encryption>,

    #[env("MAIL_USERNAME")]
    pub username: Option<String>,

    #[env("MAIL_PASSWORD")]
    pub password: Option<String>,
}

impl Smtp {
    /// The standard port for an encryption: 465 for implicit TLS, 587 for STARTTLS and 25 without either.
    pub fn default_port(encryption: Encryption) -> u16 {
        match encryption {
            Encryption::Tls => 465,
            Encryption::StartTls => 587,
            Encryption::Plaintext => 25,
        }
    }

    /// `MAIL_ENCRYPTION`, or implicit TLS on port 465 and STARTTLS anywhere else. `null` counts as unset.
    pub fn encryption(&self) -> Encryption {
        self.encryption.unwrap_or(match self.port {
            Some(465) => Encryption::Tls,
            _ => Encryption::StartTls,
        })
    }

    /// `MAIL_PORT`, or the standard port for the encryption.
    pub fn port(&self) -> u16 {
        self.port.unwrap_or_else(|| Self::default_port(self.encryption()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "lowercase")]
pub enum Encryption {
    /// Implicit TLS from the first byte (SMTPS).
    Tls,
    /// A plain connection that must upgrade with STARTTLS before anything is sent.
    StartTls,
    #[serde(rename = "none")]
    Plaintext,
}

impl FromStr for Encryption {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "tls" | "ssl" | "smtps" => Ok(Self::Tls),
            "starttls" => Ok(Self::StartTls),
            "none" => Ok(Self::Plaintext),
            _ => Err("expected `tls`, `starttls` or `none`".into()),
        }
    }
}

impl fmt::Display for Encryption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Tls => "tls",
            Self::StartTls => "starttls",
            Self::Plaintext => "none",
        })
    }
}
