use laravel::http::StatusCode;
use laravel::prelude::*;

use crate::actions::relay::{self, PASSED_ON};
use crate::actions::{installation, mail_webhooks as webhook_actions};
use crate::jobs::RecordMailNews;
use crate::models::MailWebhook;
use crate::support::mail_webhooks;

/// Takes what a mail provider tells about an email it sent. Providers give up on a slow answer, so the news itself is
/// left to the queue.
pub async fn store(Params(provider): Params<String>, request: Request) -> laravel::Result<StatusCode> {
    let Some(provider) = mail_webhooks::provider(&provider) else {
        laravel::abort!(404);
    };
    let body = request.content().map(|body| body.as_ref()).unwrap_or_default();

    if !installation::is_active().await? {
        let is_passed_on = request.header(PASSED_ON).is_some();
        let destination = if is_passed_on {
            None
        } else {
            relay::destination().await?
        };

        return Ok(match destination {
            Some(destination) => relay::pass_on_mail_webhook(&destination, &request, body).await,
            // The provider tries again later, when a server may work here.
            None => StatusCode::SERVICE_UNAVAILABLE,
        });
    }

    if mail_webhooks::is_trial(provider, &request, body) {
        return Ok(StatusCode::OK);
    }

    let Some(webhook) = MailWebhook::of(provider).await? else {
        return Ok(StatusCode::SERVICE_UNAVAILABLE);
    };
    if !mail_webhooks::is_signed(provider, &webhook.secret, &request, body) {
        return Ok(StatusCode::UNAUTHORIZED);
    }

    webhook_actions::note_receipt(&webhook).await?;
    if let Some(news) = mail_webhooks::read(provider, body) {
        RecordMailNews { news }.dispatch().await?;
    }

    Ok(StatusCode::OK)
}
