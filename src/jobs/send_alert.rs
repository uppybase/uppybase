use laravel::model::{create, update};
use laravel::queue::{Attempt, Queueable, job};
use laravel::str::Uuid;

use crate::actions::alerts::Alert;
use crate::actions::logs::{self, Event};
use crate::actions::{deliveries, installation};
use crate::automations::limits::Limits;
use crate::automations::notices;
use crate::mail::Fallback;
use crate::models::{AlertDelivery, DeliveryKind, DeliveryStatus, Incident, NotificationChannel};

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

        // The queue logs the error and keeps it with the failed job, so the secrets come out before it gets there...
        let error = laravel::Error::msg(deliveries::explain(&channel, &error));

        if i64::from(attempt.number()) < i64::from(channel.retry_attempts) {
            return Err(error);
        }

        self.give_up(&channel, &error).await?;
        attempt.fail(error);

        Ok(())
    }

    // Reached when the job runs out of tries some other way, such as by timing out on its last one,
    // and after `handle` failed it itself, which has given up on the alert already.
    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        match NotificationChannel::find(self.channel_id).await? {
            Some(channel) => self.give_up(&channel, error).await,
            None => {
                self.mark(DeliveryStatus::Failed, Some("The channel was deleted.".into()))
                    .await
            }
        }
    }

    /// Records the failure, passes the alert on to the channel's backup, and tells the admins.
    async fn give_up(&self, channel: &NotificationChannel, error: &laravel::Error) -> laravel::Result<()> {
        if self.has_given_up().await? {
            return Ok(());
        }

        self.finish(channel, Some(error)).await?;
        let fallback = self.fall_back(channel).await?;

        if let Fallback::SentTo(backup) | Fallback::HeldAt(backup) = &fallback {
            logs::record(Event::AlertPassedToBackup)
                .by_system()
                .on(channel)
                .with("alert", &self.alert.event)
                .with("monitor", self.alert.monitor.as_ref().or(self.alert.service.as_ref()))
                .with("backup", backup)
                .await?;
        }

        notices::channel_failed(channel, &error.to_string(), fallback).await;

        Ok(())
    }

    /// Sends the alert to the channel's backup as a delivery of its own, under the same limits as
    /// any other alert. An alert that was already a backup's goes no further, so a chain of
    /// backups never passes one alert along it.
    async fn fall_back(&self, channel: &NotificationChannel) -> laravel::Result<Fallback> {
        let failed = match self.delivery_id {
            Some(id) => AlertDelivery::find(id).await?,
            None => None,
        };
        let Some(failed) = failed else {
            return Ok(Fallback::Missing);
        };

        if failed.backup_for_id.is_some() {
            return Ok(Fallback::AlreadyBackup);
        }

        let backup = match channel.backup_channel_id {
            Some(id) => NotificationChannel::find(id).await?,
            None => None,
        };
        let Some(backup) = backup.filter(|backup| backup.enabled) else {
            return Ok(Fallback::Missing);
        };

        // No limit holds a summary back, wherever it ends up...
        let mut limits = Limits::outside_a_run().await?;
        let reason = match failed.kind {
            DeliveryKind::Summary => None,
            _ => limits.check(&backup).await?,
        };

        let delivery = create!(AlertDelivery {
            team_id: failed.team_id,
            flow_run_id: failed.flow_run_id,
            node_id: failed.node_id.clone(),
            notification_channel_id: Some(backup.id),
            channel_name: backup.name.clone(),
            channel_kind: backup.kind,
            incident_id: failed.incident_id,
            event: failed.event.clone(),
            kind: failed.kind,
            status: if reason.is_some() {
                DeliveryStatus::Held
            } else {
                DeliveryStatus::Queued
            },
            held_by: reason,
            backup_for_id: Some(failed.id),
            created_at: laravel::now(),
        })
        .await?;

        if reason.is_some() {
            limits.held(&delivery, &backup).await?;

            return Ok(Fallback::HeldAt(backup.name));
        }

        SendAlert {
            channel_id: backup.id,
            alert: self.alert.clone(),
            delivery_id: Some(delivery.id),
        }
        .dispatch()
        .await?;

        Ok(Fallback::SentTo(backup.name))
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
            AlertDelivery::query().filter(AlertDelivery::id.eq(id)).delete().await?;
        }

        Ok(())
    }

    /// Logs how the alert ended, and keeps that on its record.
    async fn finish(&self, channel: &NotificationChannel, error: Option<&laravel::Error>) -> laravel::Result<()> {
        let error = deliveries::record(channel, &self.alert, error).await?;
        let status = match error {
            Some(_) => DeliveryStatus::Failed,
            None => DeliveryStatus::Sent,
        };

        self.mark(status, error).await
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
