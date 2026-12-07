use laravel::inertia::{self, Page, props};
use laravel::model::update;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::actions::logs::{self, Event};
use crate::automations::scope;
use crate::http::toast;
use crate::models::{AlertDelivery, AlertingSettings, DeliveryKind, DeliveryStatus, HoldReason, NotificationChannel};

#[laravel::input]
#[validate(authenticated)]
pub struct AlertingForm {
    /// Empty turns the limit off.
    #[validate(between(10, 100000), label = "alerts per hour")]
    max_alerts_per_hour: Option<i32>,
}

pub async fn edit() -> laravel::Result<Page> {
    let settings = AlertingSettings::current().await?;
    let now = laravel::now().timestamp();
    let sent_last_hour = scope::deliveries()
        .filter(
            AlertDelivery::status.is_in(DeliveryStatus::OUT)
                & AlertDelivery::kind.ne(DeliveryKind::Summary)
                & AlertDelivery::created_at.gt(now.minus(1.hours())),
        )
        .count()
        .await?;

    let mut held_last_day = serde_json::Map::new();
    for (name, reason) in [
        ("channel_limit", HoldReason::ChannelLimit),
        ("flow_limit", HoldReason::FlowLimit),
        ("global_limit", HoldReason::GlobalLimit),
    ] {
        let held = scope::deliveries()
            .filter(AlertDelivery::held_by.eq(reason) & AlertDelivery::created_at.gt(now.minus(1.days())))
            .count()
            .await?;

        held_last_day.insert(name.to_owned(), json!(held));
    }

    let channels = NotificationChannel::query()
        .order_by(NotificationChannel::name.asc())
        .order_by(NotificationChannel::id.asc())
        .get()
        .await?;
    let channels: Vec<Value> = channels
        .iter()
        .map(|channel| {
            let backup = channel
                .backup_channel_id
                .and_then(|id| channels.iter().find(|backup| backup.id == id))
                .map(|backup| &backup.name);

            json!({
                "id": channel.id,
                "name": channel.name,
                "kind": channel.kind,
                "rate_limit": channel.rate_limit(),
                "retry_attempts": channel.retry_attempts,
                "backup": backup,
            })
        })
        .collect();

    Ok(inertia::render(
        "settings/Alerting",
        props! {
            settings => json!({ "max_alerts_per_hour": settings.max_alerts_per_hour }),
            usage => json!({
                "sent_last_hour": sent_last_hour,
                "held_last_day": held_last_day,
                "tripped_at": settings.tripped_lately(),
            }),
            channels,
        },
    ))
}

pub async fn update(Valid(form): Valid<AlertingForm>) -> laravel::Result<Redirect> {
    let mut settings = AlertingSettings::current().await?;

    update!(settings {
        max_alerts_per_hour: form.max_alerts_per_hour
    })
    .await?;

    logs::record(Event::AlertingSettingsUpdated)
        .with("limit", settings.max_alerts_per_hour)
        .await?;
    toast::success("alerting_settings_saved", "")?;

    Ok(Redirect::back())
}
