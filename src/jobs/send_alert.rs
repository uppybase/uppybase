use laravel::model::update;
use laravel::queue::{Attempt, Queueable, job};
use laravel::str::Uuid;

use crate::actions::alerts::{self, Alert};
use crate::models::{AlertDelivery, DeliveryStatus, Incident, NotificationChannel};

#[derive(Queueable)]
pub struct SendAlert {
    pub channel_id: Uuid,
    pub alert: Alert,
    /// The record of this alert, which says when it was delivered or every attempt failed.
    #[serde(default)]
    pub delivery_id: Option<Uuid>,
}

// `tries` is the most a channel may ask for; each channel's own number of attempts ends the job sooner.
#[job(tries = 5, backoff = [10.seconds(), 1.minutes()], timeout = 30.seconds())]
impl SendAlert {
    async fn handle(self, attempt: &Attempt) -> laravel::Result<()> {
        let Some(channel) = NotificationChannel::find(self.channel_id).await? else {
            return Ok(());
        };

        // Turned off since the alert was recorded: nothing goes out, and the record should not say it did...
        if !channel.enabled {
            return self
                .mark_failed(&laravel::Error::msg(
                    "The channel was turned off before the alert went out.",
                ))
                .await;
        }

        if self.outlived_its_incident().await? {
            return self.forget().await;
        }

        let Err(error) = alerts::deliver(&channel, &self.alert).await else {
            return self.mark(DeliveryStatus::Sent, None).await;
        };

        if i64::from(attempt.number()) < i64::from(channel.retry_attempts) {
            return Err(error);
        }

        self.mark_failed(&error).await?;
        attempt.fail(error);

        Ok(())
    }

    // Reached when the job runs out of tries some other way, such as by timing out on its last one.
    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        self.mark_failed(error).await
    }

    /// A reminder still waiting for its turn (or a retry) when the outage ended; sent now, it would
    /// arrive next to, or after, the recovery and say the monitor is still down.
    async fn outlived_its_incident(&self) -> laravel::Result<bool> {
        let Some(incident_id) = self
            .alert
            .incident_id
            .filter(|_| self.alert.event == "monitor.still_down")
        else {
            return Ok(false);
        };

        Ok(Incident::find(incident_id)
            .await?
            .is_some_and(|incident| incident.resolved_at.is_some()))
    }

    async fn forget(&self) -> laravel::Result<()> {
        if let Some(id) = self.delivery_id {
            AlertDelivery::query().filter(AlertDelivery::id.eq(id)).delete().await?;
        }

        Ok(())
    }

    async fn mark_failed(&self, error: &laravel::Error) -> laravel::Result<()> {
        self.mark(DeliveryStatus::Failed, Some(error.to_string())).await
    }

    async fn mark(&self, status: DeliveryStatus, error: Option<String>) -> laravel::Result<()> {
        let Some(id) = self.delivery_id else {
            return Ok(());
        };

        update!(AlertDelivery::query().filter(AlertDelivery::id.eq(id)) {
            status,
            error,
        })
        .await?;

        Ok(())
    }
}
