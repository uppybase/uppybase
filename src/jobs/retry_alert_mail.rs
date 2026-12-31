use laravel::prelude::*;
use laravel::queue::{Attempt, Queueable, job};
use laravel::str::Uuid;

use crate::actions::alerts::Alert;
use crate::actions::{deliveries, installation, mail_log};
use crate::models::{AlertDelivery, DeliveryStatus, Incident, NotificationChannel};
use crate::support::mail_verdict::Verdict;

/// A wait this long takes the email past the hour it is tried for.
const TOO_LONG_SECONDS: i64 = 3_600;

/// Keeps trying an alert email its provider could not take, for an hour, after the channel used up its own attempts
/// and its backup was told. Every attempt has the same reference, so a provider that knows it sends the email once.
#[derive(Queueable)]
pub struct RetryAlertMail {
    pub channel_id: Uuid,
    pub alert: Alert,
    pub delivery_id: Uuid,
}

#[job(queue = "alerts", retry_for = 1.hours(), backoff = [3.minutes(), 5.minutes(), 10.minutes()], timeout = 30.seconds())]
impl RetryAlertMail {
    async fn handle(self, attempt: &Attempt) -> laravel::Result<()> {
        // Another server does the work now, or the channel is no longer wanted.
        let channel = NotificationChannel::find(self.channel_id).await?;
        let Some(channel) = channel.filter(|channel| channel.enabled) else {
            return mail_log::give_up(self.delivery_id, "The channel was turned off or deleted.").await;
        };
        if !installation::is_active().await? {
            return mail_log::give_up(self.delivery_id, "This server is no longer the active one.").await;
        }

        let mut alert = self.alert.clone();
        if let Some(incident) = self.resolved_incident().await? {
            if self.somebody_was_told(&incident).await? {
                return mail_log::give_up(self.delivery_id, "The outage was over before this could be sent.").await;
            }
            // No recovery follows for a channel that never heard of the outage, so this is all it will ever hear.
            alert = alert.once_over(&incident);
        }

        let Err(error) = deliveries::deliver(&channel, &alert, Some(self.delivery_id)).await else {
            if let Err(error) = deliveries::finish(&channel, &alert, Some(self.delivery_id), None).await {
                laravel::report(error);
            }

            return Ok(());
        };

        let verdict = Verdict::of(&error);
        let error = laravel::Error::msg(deliveries::explain(&channel, &error));
        match verdict {
            Verdict::Temporary { wait_seconds: None } => return Err(error),
            Verdict::Temporary {
                wait_seconds: Some(wait),
            } if wait < TOO_LONG_SECONDS => attempt.release(wait.max(60).seconds()),
            _ => attempt.fail(error),
        }

        Ok(())
    }

    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        mail_log::give_up(self.delivery_id, &error.to_string()).await
    }

    /// Whether the backup got the alert, or this channel heard of the outage in another one and hears of its end too.
    async fn somebody_was_told(&self, incident: &Incident) -> laravel::Result<bool> {
        let backup = deliveries::backup_of(self.delivery_id).await?;
        if backup.is_some_and(|backup| backup.status != DeliveryStatus::Failed) {
            return Ok(true);
        }

        AlertDelivery::query()
            .filter(AlertDelivery::incident_id.eq(incident.id))
            .filter(AlertDelivery::notification_channel_id.eq(self.channel_id))
            .filter(AlertDelivery::status.eq(DeliveryStatus::Sent))
            .exists()
            .await
    }

    /// The incident an outage alert is about, once it is over. A recovery is news whenever it arrives.
    async fn resolved_incident(&self) -> laravel::Result<Option<Incident>> {
        let Some(id) = self.alert.incident_id.filter(|_| !self.alert.is_recovery()) else {
            return Ok(None);
        };

        Ok(Incident::find(id)
            .await?
            .filter(|incident| incident.resolved_at.is_some()))
    }
}
