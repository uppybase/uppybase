use app::models::{
    AlertDelivery, AlertingSettings, DeliveryKind, DeliveryStatus, HoldReason, NotificationChannel, User,
};
use laravel::model::{create, update};
use laravel::testing::prelude::*;

#[laravel::test]
async fn only_admins_reach_the_alerting_settings(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;

    app.get("/alerting/limits").await.assert_redirect_to("/login");
    app.get("/alerting/limits").acting_as(&viewer).await.assert_forbidden();
    app.put("/alerting/limits")
        .acting_as(&viewer)
        .json(json!({ "max_alerts_per_hour": 20 }))
        .await
        .assert_forbidden();

    assert_eq!(AlertingSettings::current().await?.max_alerts_per_hour, Some(300));

    Ok(())
}

#[laravel::test]
async fn the_old_address_in_settings_leads_to_the_limits(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    app.get("/settings/alerting")
        .acting_as(&admin)
        .await
        .assert_redirect_to("/alerting/limits");

    Ok(())
}

#[laravel::test]
async fn the_page_shows_the_limit_how_close_it_is_and_what_each_channel_takes(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let ops = create!(NotificationChannel::factory() { name: "Ops" }).await?;
    let pager = create!(NotificationChannel::factory() {
        name: "Pager",
        rate_limit_count: None::<i32>,
        retry_attempts: 5_i16,
    })
    .await?;
    update!(NotificationChannel::query().filter(NotificationChannel::id.eq(ops.id)) {
        backup_channel_id: Some(pager.id)
    })
    .await?;
    let delivery = |kind: DeliveryKind, held_by: Option<HoldReason>, minutes_ago: i64| {
        create!(AlertDelivery {
            notification_channel_id: Some(ops.id),
            channel_name: ops.name.clone(),
            channel_kind: ops.kind,
            event: "monitor.down",
            kind,
            status: if held_by.is_some() {
                DeliveryStatus::Held
            } else {
                DeliveryStatus::Sent
            },
            held_by,
            created_at: laravel::now().timestamp().minus(minutes_ago.minutes()),
        })
    };
    delivery(DeliveryKind::Alert, None, 5).await?;
    delivery(DeliveryKind::Reminder, None, 50).await?;
    // Neither a summary nor what was sent more than an hour ago counts towards the hour.
    delivery(DeliveryKind::Summary, None, 5).await?;
    delivery(DeliveryKind::Alert, None, 61).await?;
    delivery(DeliveryKind::Alert, Some(HoldReason::ChannelLimit), 5).await?;
    delivery(DeliveryKind::Alert, Some(HoldReason::ChannelLimit), 23 * 60).await?;
    delivery(DeliveryKind::Alert, Some(HoldReason::ChannelLimit), 25 * 60).await?;
    delivery(DeliveryKind::Alert, Some(HoldReason::GlobalLimit), 30).await?;
    // One still in the queue counts as sent, as it does towards the limit.
    create!(AlertDelivery {
        notification_channel_id: Some(ops.id),
        channel_name: ops.name.clone(),
        channel_kind: ops.kind,
        event: "monitor.down",
        kind: DeliveryKind::Alert,
        status: DeliveryStatus::Queued,
        created_at: laravel::now(),
    })
    .await?;

    app.get("/alerting/limits")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("settings", json!({ "max_alerts_per_hour": 300 }))
        .equals(
            "usage",
            json!({
                "sent_last_hour": 3,
                "held_last_day": { "channel_limit": 2, "flow_limit": 0, "global_limit": 1 },
                "tripped_at": null,
            }),
        )
        .equals(
            "channels",
            json!([
                {
                    "id": ops.id,
                    "name": "Ops",
                    "kind": "webhook",
                    "rate_limit": { "count": 30, "window_seconds": 600 },
                    "retry_attempts": 3,
                    "backup": "Pager",
                },
                {
                    "id": pager.id,
                    "name": "Pager",
                    "kind": "webhook",
                    "rate_limit": null,
                    "retry_attempts": 5,
                    "backup": null,
                },
            ]),
        );

    Ok(())
}

#[laravel::test]
async fn the_page_says_since_when_the_limit_holds_alerts_back(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let mut settings = AlertingSettings::current().await?;
    update!(settings {
        tripped_at: laravel::now().timestamp().minus(20.minutes())
    })
    .await?;

    let page = app.get("/alerting/limits").acting_as(&admin).await.assert_inertia();
    page.component("alerting/Limits").has("usage.tripped_at");

    // A trip lasts an hour.
    app.travel(41.minutes());
    app.get("/alerting/limits")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("usage.tripped_at", json!(null));

    Ok(())
}

#[laravel::test]
async fn the_limit_can_be_changed_and_turned_off(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    app.put("/alerting/limits")
        .acting_as(&admin)
        .from("/alerting/limits")
        .json(json!({ "max_alerts_per_hour": 1200 }))
        .follow_redirects()
        .await
        .assert_inertia()
        .flash("toast.key", "alerting_settings_saved")
        .equals("settings.max_alerts_per_hour", 1200);

    app.put("/alerting/limits")
        .acting_as(&admin)
        .from("/alerting/limits")
        .json(json!({ "max_alerts_per_hour": null }))
        .await
        .assert_redirect_to("/alerting/limits");
    assert_eq!(AlertingSettings::current().await?.max_alerts_per_hour, None);

    for out_of_range in [9, 100_001, 0, -5] {
        app.put("/alerting/limits")
            .acting_as(&admin)
            .from("/alerting/limits")
            .json(json!({ "max_alerts_per_hour": out_of_range }))
            .await
            .assert_invalid(&["max_alerts_per_hour"]);
    }
    assert_eq!(AlertingSettings::current().await?.max_alerts_per_hour, None);
    app.assert_database_count("alerting_settings", 1).await;

    Ok(())
}
