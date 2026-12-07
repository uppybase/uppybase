use laravel::model::update;
use laravel::queue::{Attempt, Queueable, job};
use laravel::str::Uuid;

use crate::actions::alerts::{self, Alert};
use crate::models::{AlertDelivery, DeliveryStatus, NotificationChannel};

#[derive(Queueable)]
pub struct SendAlert {
    pub channel_id: Uuid,
    pub alert: Alert,
    /// The record of this alert, which learns of it when every attempt has failed.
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

        let Err(error) = alerts::deliver(&channel, &self.alert).await else {
            return Ok(());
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

    async fn mark_failed(&self, error: &laravel::Error) -> laravel::Result<()> {
        let Some(id) = self.delivery_id else {
            return Ok(());
        };

        update!(AlertDelivery::query().filter(AlertDelivery::id.eq(id)) {
            status: DeliveryStatus::Failed,
            error: Some(error.to_string()),
        })
        .await?;

        Ok(())
    }
}
