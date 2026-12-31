use laravel::cache;
use laravel::mail as mailer;
use laravel::prelude::*;

use crate::actions::alert_worker;
use crate::actions::logs::{self, Event};
use crate::automations::events::Payload;
use crate::mail::{self, AlertingFailed, AlertsPaused, ChannelFailed, Fallback};
use crate::models::{NotificationChannel, RecordedEvent, Role, User};

/// Emails every admin that a monitor went down without anyone being alerted. A failure to send it
/// is only logged: it must not undo or retry the work that found the problem.
pub async fn nobody_alerted(event: &RecordedEvent, reason: &str) {
    // One outage is one warning, however often its event is matched and however many flows fail on it...
    let key = format!("automations:nobody_alerted:{}", event.id);
    if matches!(cache::add(&key, true, 1.days()).await, Ok(false)) {
        return;
    }

    let monitor = Payload::of(event)
        .monitor
        .map_or_else(|| "A monitor".to_owned(), |monitor| monitor.name);

    let entry = logs::record(Event::NobodyAlerted)
        .by_system()
        .with("monitor", &monitor)
        .with("reason", reason);
    if let Err(error) = entry.await {
        laravel::report(error);
    }

    if let Err(error) = email_admins(monitor, reason).await {
        tracing::warn!(%error, "the admins could not be emailed about a monitor nobody was alerted of");
    }
}

async fn email_admins(monitor: String, reason: &str) -> laravel::Result<()> {
    let sender = mail::sender().await?;
    let admins = User::query().filter(User::role.eq(Role::Admin)).get().await?;

    for admin in &admins {
        mailer::to(admin)
            .queue(AlertingFailed {
                sender: sender.clone(),
                monitor: monitor.clone(),
                reason: reason.to_owned(),
            })
            .on_queue(alert_worker::QUEUE)
            .await?;
    }

    Ok(())
}

/// Emails every admin that the installation's alert limit was reached and alerts are being held.
/// Like the notice above, a failure to send it is only logged.
pub async fn alerts_paused(limit: i32) {
    if let Err(error) = logs::record(Event::AlertLimitReached)
        .by_system()
        .with("limit", limit)
        .await
    {
        laravel::report(error);
    }

    if let Err(error) = email_admins_of_the_pause(limit).await {
        tracing::warn!(%error, "the admins could not be emailed that the alert limit was reached");
    }
}

async fn email_admins_of_the_pause(limit: i32) -> laravel::Result<()> {
    let sender = mail::sender().await?;
    let admins = User::query().filter(User::role.eq(Role::Admin)).get().await?;

    for admin in &admins {
        mailer::to(admin)
            .queue(AlertsPaused {
                sender: sender.clone(),
                limit,
            })
            .on_queue(alert_worker::QUEUE)
            .await?;
    }

    Ok(())
}

/// Emails every admin that a channel could not deliver an alert, at most once per channel an hour:
/// a channel that is down fails every alert, and one email says as much as a hundred.
pub async fn channel_failed(channel: &NotificationChannel, error: &str, fallback: Fallback) {
    let key = format!("alerting:channel_failed:{}", channel.id);
    if matches!(cache::add(&key, true, 1.hours()).await, Ok(false)) {
        return;
    }

    if let Err(error) = email_admins_of_the_failure(channel, error, fallback).await {
        tracing::warn!(%error, "the admins could not be emailed that a channel failed to deliver");
    }
}

async fn email_admins_of_the_failure(
    channel: &NotificationChannel,
    error: &str,
    fallback: Fallback,
) -> laravel::Result<()> {
    let sender = mail::sender().await?;
    let admins = User::query().filter(User::role.eq(Role::Admin)).get().await?;

    for admin in &admins {
        mailer::to(admin)
            .queue(ChannelFailed {
                sender: sender.clone(),
                channel: channel.name.clone(),
                error: error.to_owned(),
                fallback: fallback.clone(),
            })
            .on_queue(alert_worker::QUEUE)
            .await?;
    }

    Ok(())
}
