use laravel::crypt::Encrypted;
use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::models::MailProvider;

/// The secret a mail provider signs its webhooks with. It stands apart from the mail settings, because news about
/// emails sent before a switch to another provider keeps coming for days.
#[model(table = "mail_webhooks")]
pub struct MailWebhook {
    pub id: Uuid,
    pub provider: MailProvider,
    #[serde(skip)]
    pub secret: Encrypted<String>,
    pub last_received_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl MailWebhook {
    pub async fn of(provider: MailProvider) -> laravel::Result<Option<Self>> {
        Self::query().filter(MailWebhook::provider.eq(provider)).first().await
    }
}
