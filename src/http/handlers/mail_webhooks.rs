use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::mail_webhooks as webhook_actions;
use crate::http::handlers::mail_settings;
use crate::http::toast;
use crate::support::mail_webhooks;

#[laravel::input]
#[validate(authenticated)]
pub struct WebhookForm {
    #[validate(required, min_length(8), max_length(255))]
    signing_secret: String,
}

pub async fn update(Params(provider): Params<String>, Valid(form): Valid<WebhookForm>) -> laravel::Result<Redirect> {
    let Some(provider) = mail_webhooks::provider(&provider) else {
        laravel::abort!(404);
    };
    if form.signing_secret == mail_webhooks::MAILERSEND_TEST_SECRET {
        invalid!(signing_secret => "This is the secret MailerSend signs its tests with, which everyone knows. Use the one of your webhook.");
    }

    webhook_actions::save(provider, form.signing_secret).await?;
    toast::success("mail_webhook_saved", "")?;

    Ok(redirect!(mail_settings::edit))
}

pub async fn destroy(Params(provider): Params<String>) -> laravel::Result<Redirect> {
    let Some(provider) = mail_webhooks::provider(&provider) else {
        laravel::abort!(404);
    };

    webhook_actions::forget(provider).await?;
    toast::success("mail_webhook_removed", "")?;

    Ok(redirect!(mail_settings::edit))
}
