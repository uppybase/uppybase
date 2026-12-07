use app::actions::connections::Connection;
use app::actions::monitors;
use app::actions::probes::Outcome;
use app::events::{CertificateExpiring, CertificateRenewed, MonitorStatusChanged, MonitorStillDown};
use app::jobs::SendAlert;
use app::listeners::{
    alert_channels, remind_channels, tell_channels_of_a_renewed_certificate, warn_channels_of_an_expiring_certificate,
};
use app::models::{Flow, FlowOrigin, Incident, Monitor, MonitorStatus, NotificationChannel};
use laravel::model::create;
use laravel::queue::Pushed;
use laravel::testing::prelude::*;
use laravel::{event, queue};

async fn fail(monitor: &Monitor) -> laravel::Result<Monitor> {
    let mut monitor = Monitor::find_or_fail(monitor.id).await?;

    while monitor.status != MonitorStatus::Down {
        monitor = monitors::record(monitor, Outcome::down("Unexpected status 503")).await?;
    }

    Ok(monitor)
}

async fn still_failing(monitor: &Monitor) -> laravel::Result<Monitor> {
    monitors::record(
        Monitor::find_or_fail(monitor.id).await?,
        Outcome::down("Unexpected status 503"),
    )
    .await
}

async fn recover(monitor: &Monitor) -> laravel::Result<Monitor> {
    monitors::record(Monitor::find_or_fail(monitor.id).await?, Outcome::up(Some(120), None)).await
}

async fn see_certificate(monitor: &Monitor, days_left: i64) -> laravel::Result<Monitor> {
    let outcome = Outcome {
        connection: Connection {
            certificate_expires_at: Some(laravel::now().timestamp().plus(days_left.days())),
            ..Connection::default()
        },
        ..Outcome::up(Some(120), None)
    };

    monitors::record(Monitor::find_or_fail(monitor.id).await?, outcome).await
}

/// Lets the flows that wait act on the time that has passed.
async fn wake(app: &Application) {
    app.command("workflow:recover").await.assert_successful();
}

#[laravel::test]
async fn an_installation_starts_with_the_alerting_monitors_always_had(_app: Application) -> laravel::Result<()> {
    let flows = Flow::query().order_by(Flow::name.asc()).get().await?;
    let names: Vec<&str> = flows.iter().map(|flow| flow.name.as_str()).collect();

    assert_eq!(
        names,
        [
            "Certificate expiring",
            "Certificate renewed",
            "Down alerts",
            "Recovery alerts"
        ]
    );
    assert!(
        flows
            .iter()
            .all(|flow| { flow.enabled && flow.origin == FlowOrigin::Default && flow.published_version_id.is_some() })
    );

    for flow in &flows {
        let version = app::automations::flows::published(flow)
            .await?
            .expect("a published version");
        assert_eq!(app::automations::flows::issues(&version.graph).await?, []);
    }

    Ok(())
}

// The listeners are what alerted before automations. As long as they exist, each test below runs the
// same outage through them and through the default flows and holds both to the same alerts...
#[laravel::test]
async fn an_outage_alerts_reminds_and_announces_the_recovery_like_the_listeners_did(
    app: Application,
) -> laravel::Result<()> {
    app.freeze_time();
    let _events = event::fake();
    let enabled = NotificationChannel::factory().create().await?;
    let disabled = NotificationChannel::factory().disabled().create().await?;
    let monitor =
        create!(Monitor::factory() { name: "API", status: MonitorStatus::Up, reminder_minutes: Some(30) }).await?;

    let down = |job: &Pushed<SendAlert>| {
        job.channel_id == enabled.id
            && job.alert.event == "monitor.down"
            && job.alert.title == "API is down"
            && job.alert.body == "Unexpected status 503"
            && job.alert.incident_id.is_some()
            && job
                .alert
                .url
                .as_deref()
                .is_some_and(|url| url.ends_with(&format!("/monitors/{}", monitor.id)))
    };
    let reminder = |job: &Pushed<SendAlert>| {
        job.channel_id == enabled.id
            && job.alert.event == "monitor.still_down"
            && job.alert.title == "API is still down"
            && job.alert.body == "Down for 30m. Unexpected status 503"
    };
    let second_reminder = |job: &Pushed<SendAlert>| {
        job.alert.event == "monitor.still_down" && job.alert.body == "Down for 1h 0m. Unexpected status 503"
    };
    let recovery = |job: &Pushed<SendAlert>| {
        job.channel_id == enabled.id
            && job.alert.event == "monitor.up"
            && job.alert.title == "API is up again"
            && job.alert.body == "Recovered after 1h 5m."
    };

    // Through the flows.
    let queue = queue::fake().only::<SendAlert>();
    fail(&monitor).await?;
    queue.assert_pushed_times::<SendAlert>(1);
    queue.assert_pushed_where::<SendAlert>(down);

    app.travel(29.minutes());
    wake(&app).await;
    queue.assert_pushed_times::<SendAlert>(1);

    app.travel(1.minutes());
    wake(&app).await;
    queue.assert_pushed_times::<SendAlert>(2);
    queue.assert_pushed_where::<SendAlert>(reminder);

    // The period counts from the reminder...
    app.travel(29.minutes());
    wake(&app).await;
    queue.assert_pushed_times::<SendAlert>(2);
    app.travel(1.minutes());
    wake(&app).await;
    queue.assert_pushed_times::<SendAlert>(3);
    queue.assert_pushed_where::<SendAlert>(second_reminder);

    app.travel(5.minutes());
    recover(&monitor).await?;
    queue.assert_pushed_times::<SendAlert>(4);
    queue.assert_pushed_where::<SendAlert>(recovery);

    app.travel(2.hours());
    wake(&app).await;
    queue.assert_pushed_times::<SendAlert>(4);
    queue.assert_not_pushed_where::<SendAlert>(|job| job.channel_id == disabled.id);
    drop(queue);

    // Through the listeners.
    let queue = queue::fake().only::<SendAlert>();
    app.travel_back();
    app.freeze_time();
    let mut incident = create!(Incident {
        monitor: &monitor,
        cause: "Unexpected status 503",
        started_at: laravel::now(),
    })
    .await?;
    let incident_id = incident.id;
    let changed = |status| MonitorStatusChanged {
        monitor_id: monitor.id,
        status,
        incident_id,
    };
    let still_down = || MonitorStillDown {
        monitor_id: monitor.id,
        incident_id,
    };

    app.listener(alert_channels, changed(MonitorStatus::Down)).await?;
    queue.assert_pushed_times::<SendAlert>(1);
    queue.assert_pushed_where::<SendAlert>(down);

    app.travel(30.minutes());
    app.listener(remind_channels, still_down()).await?;
    queue.assert_pushed_where::<SendAlert>(reminder);
    app.travel(30.minutes());
    app.listener(remind_channels, still_down()).await?;
    queue.assert_pushed_where::<SendAlert>(second_reminder);

    app.travel(5.minutes());
    laravel::model::update!(incident {
        resolved_at: laravel::now()
    })
    .await?;
    app.listener(alert_channels, changed(MonitorStatus::Up)).await?;
    queue.assert_pushed_times::<SendAlert>(4);
    queue.assert_pushed_where::<SendAlert>(recovery);
    queue.assert_not_pushed_where::<SendAlert>(|job| job.channel_id == disabled.id);

    Ok(())
}

#[laravel::test]
async fn the_channels_picked_on_a_monitor_are_the_ones_alerted(app: Application) -> laravel::Result<()> {
    let _events = event::fake();
    let queue = queue::fake().only::<SendAlert>();
    let selected = NotificationChannel::factory().create().await?;
    let selected_but_disabled = NotificationChannel::factory().disabled().create().await?;
    let other = NotificationChannel::factory().create().await?;
    let picky = create!(Monitor::factory() { status: MonitorStatus::Up, alert_all_channels: false }).await?;
    picky
        .notification_channels()
        .attach([&selected, &selected_but_disabled])
        .await?;
    let silent = create!(Monitor::factory() { status: MonitorStatus::Up, alert_all_channels: false }).await?;

    fail(&picky).await?;
    fail(&silent).await?;
    recover(&picky).await?;
    recover(&silent).await?;

    queue.assert_pushed_times::<SendAlert>(2);
    queue.assert_pushed_where::<SendAlert>(|job| job.channel_id == selected.id && job.alert.event == "monitor.down");
    queue.assert_pushed_where::<SendAlert>(|job| job.channel_id == selected.id && job.alert.event == "monitor.up");
    queue.assert_not_pushed_where::<SendAlert>(|job| job.channel_id == other.id);
    wake(&app).await;
    queue.assert_pushed_times::<SendAlert>(2);

    Ok(())
}

#[laravel::test]
async fn a_monitor_without_reminders_or_one_left_alone_is_not_reminded(app: Application) -> laravel::Result<()> {
    let _events = event::fake();
    let queue = queue::fake().only::<SendAlert>();
    NotificationChannel::factory().create().await?;
    let quiet = create!(Monitor::factory() { status: MonitorStatus::Up }).await?;
    let mut paused = create!(Monitor::factory() { status: MonitorStatus::Up, reminder_minutes: Some(30) }).await?;

    fail(&quiet).await?;
    fail(&paused).await?;
    still_failing(&quiet).await?;
    queue.assert_pushed_times::<SendAlert>(2);

    paused = Monitor::find_or_fail(paused.id).await?;
    laravel::model::update!(paused { paused: true }).await?;

    app.travel(2.hours());
    wake(&app).await;
    queue.assert_pushed_times::<SendAlert>(2);

    Ok(())
}

#[laravel::test]
async fn certificate_warnings_and_renewals_reach_the_channels_like_the_listeners_did(
    app: Application,
) -> laravel::Result<()> {
    app.freeze_time();
    let _events = event::fake();
    let channel = NotificationChannel::factory().create().await?;
    let monitor = create!(Monitor::factory() {
        name: "Website",
        status: MonitorStatus::Up,
        certificate_warning_days: 14,
    })
    .await?;

    let expiring = |job: &Pushed<SendAlert>| {
        job.channel_id == channel.id
            && job.alert.event == "certificate.expiring"
            && job.alert.title == "The certificate of Website expires in 9 days"
            && job.alert.incident_id.is_none()
    };
    let renewed = |job: &Pushed<SendAlert>| {
        job.channel_id == channel.id
            && job.alert.event == "certificate.renewed"
            && job.alert.title == "The certificate of Website was renewed"
            && job.alert.incident_id.is_none()
    };

    let queue = queue::fake().only::<SendAlert>();
    see_certificate(&monitor, 9).await?;
    see_certificate(&monitor, 9).await?;
    queue.assert_pushed_times::<SendAlert>(1);
    queue.assert_pushed_where::<SendAlert>(expiring);

    see_certificate(&monitor, 90).await?;
    see_certificate(&monitor, 90).await?;
    queue.assert_pushed_times::<SendAlert>(2);
    queue.assert_pushed_where::<SendAlert>(renewed);
    app.assert_database_count("incidents", 0).await;
    drop(queue);

    let queue = queue::fake().only::<SendAlert>();
    let mut monitor = Monitor::find_or_fail(monitor.id).await?;
    laravel::model::update!(monitor {
        certificate_expires_at: laravel::now().timestamp().plus(9.days())
    })
    .await?;
    app.listener(
        warn_channels_of_an_expiring_certificate,
        CertificateExpiring { monitor_id: monitor.id },
    )
    .await?;
    queue.assert_pushed_times::<SendAlert>(1);
    queue.assert_pushed_where::<SendAlert>(expiring);

    laravel::model::update!(monitor {
        certificate_expires_at: laravel::now().timestamp().plus(90.days())
    })
    .await?;
    app.listener(
        tell_channels_of_a_renewed_certificate,
        CertificateRenewed { monitor_id: monitor.id },
    )
    .await?;
    queue.assert_pushed_times::<SendAlert>(2);
    queue.assert_pushed_where::<SendAlert>(renewed);

    Ok(())
}
