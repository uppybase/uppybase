use laravel::inertia::{self, Page, Props, props};
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::actions::mail_settings::{self as mail_actions, Delivery, MailChoices};
use crate::config::mail::Encryption;
use crate::http::handlers::mail_webhook_receipts;
use crate::http::toast;
use crate::models::{MailConfig, MailProvider, MailSettings, MailWebhook, MailgunRegion};
use crate::support::mail_webhooks;

#[laravel::input]
#[validate(authenticated)]
pub struct MailForm {
    #[transform(lowercase)]
    #[validate(required, email, max_length(255))]
    from_address: String,
    #[validate(required, max_length(255))]
    from_name: String,
    #[transform(lowercase)]
    #[validate(email, max_length(255))]
    reply_to: Option<String>,
    provider: MailProvider,

    #[validate(max_length(255), regex(r"\A[A-Za-z0-9.-]+\z").message("Enter a host name or IP address, without a scheme or port."))]
    host: Option<String>,
    #[validate(min_value(1))]
    port: Option<u16>,
    encryption: Option<Encryption>,
    #[validate(max_length(255))]
    username: Option<String>,
    #[validate(max_length(255))]
    password: Option<String>,
    #[validate(max_length(255))]
    api_key: Option<String>,
    #[transform(lowercase)]
    #[validate(max_length(255), regex(r"\A[a-z0-9.-]+\z").message("Enter the domain alone, such as mg.example.com."))]
    domain: Option<String>,
    region: Option<MailgunRegion>,
}

pub async fn edit() -> laravel::Result<Page> {
    let mut props = form_props().await?;
    props.insert("webhooks", webhooks().await?);

    Ok(inertia::render("settings/Mail", props))
}

/// The providers that can say what became of an email, and whether they do so here.
async fn webhooks() -> laravel::Result<Vec<Value>> {
    let stored = MailWebhook::query().get().await?;

    mail_webhooks::PROVIDERS
        .into_iter()
        .map(|provider| {
            let webhook = stored.iter().find(|webhook| webhook.provider == provider);

            Ok(json!({
                "provider": provider,
                "address": route!(mail_webhook_receipts::store, mail_webhooks::name(provider))?,
                "is_connected": webhook.is_some(),
                "last_received_at": webhook.and_then(|webhook| webhook.last_received_at),
            }))
        })
        .collect()
}

/// What the mail form starts from: the stored settings, or the sender `.env` names.
pub async fn form_props() -> laravel::Result<Props> {
    let stored = MailSettings::current().await?;
    let mail = &laravel::config().mail;

    let settings = match &stored {
        Some(settings) => form_values(settings),
        None => json!({
            "provider": "smtp",
            "from_address": mail.from.email(),
            "from_name": mail.from.name(),
            "encryption": "starttls",
        }),
    };

    Ok(props! {
        settings,
        stored => stored.is_some(),
        env_mailer => &mail.default,
    })
}

pub async fn update(Valid(form): Valid<MailForm>) -> laravel::Result<Redirect> {
    mail_actions::save(form.choices()).await?;

    toast::success("mail_settings_saved", "")?;

    Ok(redirect!(edit))
}

pub async fn destroy() -> laravel::Result<Redirect> {
    mail_actions::forget().await?;

    toast::success("mail_settings_removed", "")?;

    Ok(redirect!(edit))
}

impl MailForm {
    pub fn choices(self) -> MailChoices {
        MailChoices {
            from_address: self.from_address,
            from_name: self.from_name,
            reply_to: self.reply_to,
            provider: self.provider,
            delivery: Delivery {
                host: self.host,
                port: self.port,
                encryption: self.encryption,
                username: self.username,
                password: self.password,
                api_key: self.api_key,
                domain: self.domain,
                region: self.region,
            },
        }
    }
}

// Passwords and API keys stay on the server: the form only learns whether one is stored, and keeps it when left blank...
fn form_values(settings: &MailSettings) -> Value {
    let mut values = json!({
        "provider": settings.config.provider(),
        "from_address": settings.from_address,
        "from_name": settings.from_name,
        "reply_to": settings.reply_to,
    });
    let delivery = match &*settings.config {
        MailConfig::Smtp {
            host,
            port,
            encryption,
            username,
            password,
        } => json!({
            "host": host,
            "port": port,
            "encryption": encryption,
            "username": username,
            "has_password": password.is_some(),
        }),
        MailConfig::Resend { .. } | MailConfig::Postmark { .. } | MailConfig::MailerSend { .. } => {
            json!({ "has_api_key": true })
        }
        // Such a key sends nothing to anyone, which the page has to say.
        MailConfig::Shipmail { key } => json!({
            "has_api_key": true,
            "is_test_key": key.starts_with("sm_test_"),
        }),
        MailConfig::Mailgun { domain, region, .. } => json!({
            "domain": domain,
            "region": region,
            "has_api_key": true,
        }),
    };

    if let (Some(values), Value::Object(delivery)) = (values.as_object_mut(), delivery) {
        values.extend(delivery);
    }

    values
}
