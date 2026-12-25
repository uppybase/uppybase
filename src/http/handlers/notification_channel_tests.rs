use laravel::prelude::*;

use crate::actions::alerts::Alert;
use crate::actions::deliveries;
use crate::actions::logs::{self, Event};
use crate::http::toast;
use crate::models::NotificationChannel;

pub async fn store(channel: NotificationChannel) -> laravel::Result<Redirect> {
    let result = deliveries::deliver(&channel, &Alert::test(), None).await;
    logs::record(Event::ChannelTested)
        .on(&channel)
        .with("delivered", result.is_ok())
        .await?;

    match result {
        Ok(()) => toast::success("channel_test_sent", &channel.name)?,
        Err(error) => toast::error(
            "channel_test_failed",
            &channel.name,
            deliveries::explain(&channel, &error),
        )?,
    }

    Ok(Redirect::back())
}
