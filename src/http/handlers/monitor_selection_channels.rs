use laravel::db;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::validation::invalid;

use crate::actions::logs::{self, Event};
use crate::actions::monitor_selections::{self, Outcome, Selection};
use crate::http::toast;
use crate::models::{Monitor, NotificationChannel};

#[laravel::input]
#[validate(authenticated)]
pub struct ChannelChoice {
    selection: Selection,
    #[validate(max_items(100))]
    notification_channel_ids: Vec<Uuid>,
    /// Only when replacing: every channel instead of the ones above, also those added later.
    #[serde(default)]
    all_channels: bool,
}

/// Alerts these channels next to the ones the monitors already alert.
pub async fn store(Valid(choice): Valid<ChannelChoice>) -> laravel::Result<Redirect> {
    change(&choice, "added", async |monitors, ids| {
        monitor_selections::add_channels(monitors, ids).await
    })
    .await
}

/// Alerts these channels and no others.
pub async fn update(Valid(choice): Valid<ChannelChoice>) -> laravel::Result<Redirect> {
    if !choice.all_channels {
        return change(&choice, "replaced", async |monitors, ids| {
            monitor_selections::replace_channels(monitors, ids).await
        })
        .await;
    }

    let outcome = db::transaction(async |_| {
        let outcome = monitor_selections::alert_all_channels(choice.selection.hold().await?).await?;
        outcome
            .log(logs::record(Event::MonitorsChannelsChanged).with("change", "all"))
            .await?;

        Ok(outcome)
    })
    .await?;
    toast::outcome("monitors_channels_changed", &outcome)?;

    Ok(Redirect::back())
}

/// Stops alerting these channels.
pub async fn destroy(Valid(choice): Valid<ChannelChoice>) -> laravel::Result<Redirect> {
    change(&choice, "removed", async |monitors, ids| {
        monitor_selections::remove_channels(monitors, ids).await
    })
    .await
}

async fn change(
    choice: &ChannelChoice,
    how: &str,
    act: impl AsyncFnOnce(Vec<Monitor>, &[Uuid]) -> laravel::Result<Outcome>,
) -> laravel::Result<Redirect> {
    let outcome = db::transaction(async |_| {
        let monitors = choice.selection.hold().await?;
        let channels = NotificationChannel::find_many(choice.notification_channel_ids.clone()).await?;

        // Without any, replacing would leave monitors that alert nobody...
        if channels.is_empty() {
            invalid!(notification_channel_ids => "Choose at least one channel.");
        }

        let ids: Vec<Uuid> = channels.iter().map(|channel| channel.id).collect();
        let names: Vec<&str> = channels.iter().map(|channel| channel.name.as_str()).collect();
        let outcome = act(monitors, &ids).await?;
        outcome
            .log(
                logs::record(Event::MonitorsChannelsChanged)
                    .with("change", how)
                    .with("channels", names),
            )
            .await?;

        Ok(outcome)
    })
    .await?;
    toast::outcome("monitors_channels_changed", &outcome)?;

    Ok(Redirect::back())
}
