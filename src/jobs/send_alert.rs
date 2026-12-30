use laravel::prelude::*;
use laravel::queue::{Attempt, Queueable, job};
use laravel::str::Uuid;

use crate::actions::alerts::Alert;
use crate::actions::logs::{self, Event};
use crate::actions::{deliveries, installation, mail_log};
use crate::jobs::RetryAlertMail;
use crate::models::{AlertDelivery, ChannelKind, DeliveryStatus, Incident, NotificationChannel};
use crate::support::mail_verdict::Verdict;

/// A provider that wants longer than this gets it, but the backup does not wait for that.
const LONGEST_WAIT_SECONDS: i64 = 60;
/// How long after its last normal attempt an email is tried again.
const FIRST_RETRY_SECONDS: i64 = 120;

#[derive(Queueable)]
pub struct SendAlert {
    pub channel_id: Uuid,
    pub alert: Alert,
    /// The record of this alert, which says when it was delivered or every attempt failed.
    #[serde(default)]
    pub delivery_id: Option<Uuid>,
}

// `tries` is the most a channel may ask for; each channel's own number of attempts ends the job sooner.
#[job(queue = "alerts", tries = 5, backoff = [10.seconds(), 1.minutes()], timeout = 30.seconds())]
impl SendAlert {
    async fn handle(self, attempt: &Attempt) -> laravel::Result<()> {
        let Some(channel) = NotificationChannel::find(self.channel_id).await? else {
            return Ok(());
        };

        if !installation::is_active().await? {
            return self.withhold(&channel).await;
        }

        // Turned off since the alert was recorded: nothing goes out, and the record should not say it did...
        if !channel.enabled {
            let error = laravel::Error::msg("The channel was turned off before the alert went out.");

            return self.finish(&channel, Some(&error)).await;
        }

        if self.outlived_its_incident().await? {
            return self.forget().await;
        }

        let Err(error) = deliveries::deliver(&channel, &self.alert, self.delivery_id).await else {
            // The alert is out, so failing the job over its record would only send it a second time.
            if let Err(error) = self.finish(&channel, None).await {
                laravel::report(error);
            }

            return Ok(());
        };

        let verdict = Verdict::of(&error);
        // The queue logs the error and keeps it with the failed job, so the secrets come out before it gets there...
        let error = laravel::Error::msg(deliveries::explain(&channel, &error));

        let has_attempts = i64::from(attempt.number()) < i64::from(channel.retry_attempts);
        match verdict {
            // An email that is refused for good is no better off with another attempt, and the backup hears sooner.
            Verdict::Final | Verdict::Suppressed | Verdict::Unknown if channel.kind == ChannelKind::Email => {}
            Verdict::Temporary {
                wait_seconds: Some(wait),
            } if has_attempts && channel.kind == ChannelKind::Email => {
                if wait <= LONGEST_WAIT_SECONDS {
                    attempt.release(wait.max(10).seconds());

                    return Ok(());
                }
            }
            _ if has_attempts => return Err(error),
            _ => {}
        }

        self.give_up(&channel, &error, verdict).await?;
        attempt.fail(error);

        Ok(())
    }

    // Reached when the job runs out of tries some other way, such as by timing out on its last one,
    // and after `handle` failed it itself, which has given up on the alert already.
    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        match NotificationChannel::find(self.channel_id).await? {
            Some(channel) => self.give_up(&channel, error, Verdict::of(error)).await,
            None => {
                self.mark(DeliveryStatus::Failed, Some("The channel was deleted.".into()))
                    .await
            }
        }
    }

    /// Passes the alert on to the channel's backup. An email that may still get through keeps trying beside it, as a
    /// mail provider that is down for ten minutes is no reason for the alert never to arrive.
    async fn give_up(
        &self,
        channel: &NotificationChannel,
        error: &laravel::Error,
        verdict: Verdict,
    ) -> laravel::Result<()> {
        if self.has_given_up().await? {
            return Ok(());
        }

        // Queued first: a failure from here on must not cost the email its further attempts.
        if channel.kind == ChannelKind::Email
            && let Some(delivery_id) = self.delivery_id
            && let Verdict::Temporary { wait_seconds } = verdict
        {
            RetryAlertMail {
                channel_id: channel.id,
                alert: self.alert.clone(),
                delivery_id,
            }
            .dispatch()
            .delay(wait_seconds.unwrap_or_default().max(FIRST_RETRY_SECONDS).seconds())
            .await?;
        }

        deliveries::give_up(channel, &self.alert, self.delivery_id, error).await
    }

    /// A reminder still waiting for its turn (or a retry) when the outage ended; sent now, it would
    /// arrive next to, or after, the recovery and say the monitor is still down.
    async fn outlived_its_incident(&self) -> laravel::Result<bool> {
        let Some(incident_id) = self.alert.incident_id.filter(|_| {
            [
                "monitor.still_down",
                "monitor.reminders_stopped",
                "service.still_down",
                "service.reminders_stopped",
            ]
            .contains(&self.alert.event.as_str())
        }) else {
            return Ok(false);
        };

        Ok(Incident::find(incident_id)
            .await?
            .is_some_and(|incident| incident.resolved_at.is_some()))
    }

    async fn has_given_up(&self) -> laravel::Result<bool> {
        let Some(id) = self.delivery_id else {
            return Ok(false);
        };

        AlertDelivery::query()
            .filter(AlertDelivery::id.eq(id) & AlertDelivery::status.eq(DeliveryStatus::Failed))
            .exists()
            .await
    }

    /// Another server holds the same data and alerts about it, so this one keeps quiet and says so.
    async fn withhold(&self, channel: &NotificationChannel) -> laravel::Result<()> {
        logs::record(Event::AlertWithheld)
            .by_system()
            .on(channel)
            .with("alert", &self.alert.event)
            .with("monitor", self.alert.monitor.as_ref().or(self.alert.service.as_ref()))
            .await?;

        self.mark(
            DeliveryStatus::Failed,
            Some("This server is not the active one, so it sent nothing.".into()),
        )
        .await
    }

    async fn forget(&self) -> laravel::Result<()> {
        if let Some(id) = self.delivery_id {
            mail_log::give_up(id, "The outage was over before this could be sent.").await?;
            AlertDelivery::query().filter(AlertDelivery::id.eq(id)).delete().await?;
        }

        Ok(())
    }

    async fn finish(&self, channel: &NotificationChannel, error: Option<&laravel::Error>) -> laravel::Result<()> {
        deliveries::finish(channel, &self.alert, self.delivery_id, error).await
    }

    async fn mark(&self, status: DeliveryStatus, error: Option<String>) -> laravel::Result<()> {
        deliveries::mark(self.delivery_id, status, error).await
    }
}
