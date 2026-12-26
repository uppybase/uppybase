use laravel::http::client;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::actions::alerts::Alert;
use crate::actions::deliveries;
use crate::actions::logs::{self, Event};
use crate::models::NotificationChannel;

pub async fn store(notification_channel: NotificationChannel) -> laravel::Result<(StatusCode, Json<Value>)> {
    let result = deliveries::deliver(&notification_channel, &Alert::test(), None).await;
    logs::record(Event::ChannelTested)
        .on(&notification_channel)
        .with("delivered", result.is_ok())
        .await?;

    Ok(match result {
        Ok(()) => (StatusCode::OK, Json(json!({ "delivered": true }))),
        Err(error) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({
                "message": format!("The test notification could not be delivered: {}.", reason(&error)),
            })),
        ),
    })
}

// Delivery errors quote the destination URL, which holds the channel's secret, so only their kind is passed on...
fn reason(error: &laravel::Error) -> String {
    match error.downcast_ref::<client::Error>() {
        Some(error) if error.is_timeout() => "the destination did not answer in time".into(),
        Some(client::Error::Status(response)) => {
            format!("the destination answered with HTTP {}", response.status().as_u16())
        }
        Some(client::Error::Connection(_)) => "the destination could not be reached".into(),
        _ => "the delivery failed".into(),
    }
}
