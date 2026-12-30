use laravel::db;
use laravel::model::{create, update};
use laravel::prelude::*;

use crate::actions::alerts::Alert;
use crate::actions::logs::{self, Event};
use crate::actions::{deliveries, mail_log};
use crate::http::handlers::monitors;
use crate::models::{
    AlertDelivery, DeliveryStatus, Incident, MailConfig, MailKind, MailMessage, MailProvider, MailSettings, MailStatus,
    MailWebhook, Monitor, NotificationChannel,
};
use crate::support::mail_webhooks::{MailNews, Named};

/// Keeps the secret a provider signs its webhooks with, in place of the one before.
pub async fn save(provider: MailProvider, secret: String) -> laravel::Result<()> {
    match MailWebhook::of(provider).await? {
        Some(mut webhook) => {
            update!(webhook { secret }).await?;
        }
        None => {
            create!(MailWebhook { provider, secret }).await?;
        }
    }

    logs::record(Event::MailWebhookSet).with("provider", provider).await
}

pub async fn forget(provider: MailProvider) -> laravel::Result<()> {
    let removed = MailWebhook::query()
        .filter(MailWebhook::provider.eq(provider))
        .delete()
        .await?;
    if removed > 0 {
        logs::record(Event::MailWebhookRemoved)
            .with("provider", provider)
            .await?;
    }

    Ok(())
}

pub async fn note_receipt(webhook: &MailWebhook) -> laravel::Result<()> {
    update!(MailWebhook::query().filter(MailWebhook::id.eq(webhook.id)) {
        last_received_at: Some(laravel::now().timestamp()),
    })
    .await?;

    Ok(())
}

/// Finds the email some news is about.
pub async fn message_of(news: &MailNews) -> laravel::Result<Option<MailMessage>> {
    let messages = MailMessage::query().filter(MailMessage::provider.eq(news.provider));

    match &news.message {
        Named::Ours(id) => messages.filter(MailMessage::id.eq(*id)),
        Named::Theirs(id) => messages.filter(MailMessage::provider_id.eq(id)),
    }
    .first()
    .await
}

/// Notes what became of an email. An alert that bounced reached nobody, so it goes to the channel's backup after all.
pub async fn record(message: &MailMessage, news: &MailNews) -> laravel::Result<()> {
    if news.is_test && !sends_with_a_test_key().await? {
        return Ok(());
    }

    let status = news.status;
    let happened_at = news.happened_at.unwrap_or_else(|| laravel::now().timestamp());

    // The row and what follows from it stand or fall together: the next attempt at a row that was changed already
    // would think there is nothing left to do.
    db::transaction(async |_| {
        let further =
            MailMessage::query().filter(MailMessage::id.eq(message.id) & MailMessage::status.is_in(status.earlier()));
        let changed = update!(further {
            status,
            // Without an address there is nobody left to quote either.
            error: news.reason.clone().filter(|_| message.recipient.is_some()),
            delivered_at: match status {
                MailStatus::Delivered => Some(happened_at),
                _ => message.delivered_at,
            },
            failed_at: matches!(status, MailStatus::Bounced | MailStatus::Complained).then_some(happened_at),
        })
        .await?;
        if changed == 0 {
            return Ok(());
        }

        match status {
            MailStatus::Bounced => {
                mail_log::tell(Event::MailBounced, message.kind, message.provider).await?;
                if message.kind == MailKind::Alert {
                    alert_bounced(message, news.reason.as_deref()).await?;
                }
            }
            MailStatus::Complained => {
                mail_log::tell(Event::MailComplained, message.kind, message.provider).await?;
            }
            _ => {}
        }

        Ok(())
    })
    .await
}

async fn sends_with_a_test_key() -> laravel::Result<bool> {
    Ok(MailSettings::current().await?.is_some_and(
        |settings| matches!(&*settings.config, MailConfig::Shipmail { key } if key.starts_with("sm_test_")),
    ))
}

async fn alert_bounced(message: &MailMessage, reason: Option<&str>) -> laravel::Result<()> {
    let delivery = match message.alert_delivery_id {
        Some(id) => AlertDelivery::find(id).await?,
        None => None,
    };
    let Some(delivery) = delivery else {
        return Ok(());
    };
    let error = laravel::Error::msg(match reason {
        Some(reason) => format!("The email bounced: {reason}"),
        None => "The email bounced.".to_owned(),
    });

    let channel = match delivery.notification_channel_id {
        Some(id) => NotificationChannel::find(id).await?,
        None => None,
    };
    let Some(channel) = channel else {
        return deliveries::mark(Some(delivery.id), DeliveryStatus::Failed, Some(error.to_string())).await;
    };

    let incident = match delivery.incident_id {
        Some(id) => Incident::find(id).await?,
        None => None,
    };
    let monitor = match incident.as_ref().and_then(|incident| incident.monitor_id) {
        Some(id) => Monitor::find(id).await?,
        None => None,
    };
    let alert = bounced_alert(message, &delivery, incident.as_ref(), monitor.as_ref())?;

    // The end of an outage has an email of its own, so nobody needs to hear of its beginning any more.
    let is_over = !alert.is_recovery() && incident.is_some_and(|incident| incident.resolved_at.is_some());
    let was_passed_on = deliveries::backup_of(delivery.id).await?.is_some();
    if is_over || was_passed_on {
        return deliveries::finish(&channel, &alert, Some(delivery.id), Some(&error)).await;
    }

    deliveries::give_up(&channel, &alert, Some(delivery.id), &error).await
}

/// The alert an email held, as far as what is kept of it goes.
fn bounced_alert(
    message: &MailMessage,
    delivery: &AlertDelivery,
    incident: Option<&Incident>,
    monitor: Option<&Monitor>,
) -> laravel::Result<Alert> {
    let mut body = "The email about this bounced, so this comes later than it should.".to_owned();
    if let Some(cause) = incident.and_then(|incident| incident.cause.as_deref()) {
        body = format!("{cause}\n\n{body}");
    }

    let url = match monitor {
        Some(monitor) => Some(route!(monitors::show, monitor)?),
        None => None,
    };

    Ok(Alert {
        event: delivery.event.clone(),
        title: message.subject.clone(),
        body,
        occurred_at: message.created_at,
        incident_id: delivery.incident_id,
        monitor: monitor.map(|monitor| monitor.name.clone()),
        url,
        ..Alert::test()
    })
}
