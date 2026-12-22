use app::actions::alerts::Alert;
use app::actions::backups::{self, Settings};
use app::actions::{engine, installation, monitors, uptime};
use app::jobs::{CheckMonitor, RunBackup, SendAlert};
use app::models::{
    AlertDelivery, BackupFrequency, DayOfWeek, DeliveryKind, DeliveryStatus, Installation, InstallationRole, LogEntry,
    Monitor, NotificationChannel, User,
};
use laravel::http::client;
use laravel::model::create;
use laravel::queue;
use laravel::testing::prelude::*;

const QUESTION: &str = "Two active servers with the same data send every alert twice. Has the other one stopped?";

async fn logged(event: &str) -> laravel::Result<bool> {
    LogEntry::query().filter(LogEntry::event.eq(event)).exists().await
}

#[laravel::test]
async fn a_new_installation_is_active(_app: Application) -> laravel::Result<()> {
    assert_eq!(installation::role().await?, InstallationRole::Active);
    assert!(!installation::activate().await?);

    Ok(())
}

#[laravel::test]
async fn a_server_on_standby_queues_no_checks(_app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    Monitor::factory().create().await?;
    installation::stand_by().await?;

    monitors::dispatch_due().await?;

    queue.assert_nothing_pushed();
    // The scheduler runs and says so, or the overview would tell people to start it.
    assert!(engine::health().await?.scheduler);
    assert!(logged("installation.stood_by").await?);

    Ok(())
}

#[laravel::test]
async fn a_server_on_standby_makes_no_scheduled_backup(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    backups::configure(Settings {
        frequency: BackupFrequency::Daily,
        run_at: "02:00".into(),
        weekday: DayOfWeek::Monday,
        timezone: "UTC".into(),
        keep: 7,
        local_enabled: true,
        s3: None,
    })
    .await?;
    installation::stand_by().await?;

    app.travel(2.days());
    backups::dispatch_due().await?;
    queue.assert_nothing_pushed();

    installation::activate().await?;
    backups::dispatch_due().await?;
    queue.assert_pushed_times::<RunBackup>(1);

    Ok(())
}

#[laravel::test]
async fn a_server_on_standby_withholds_an_alert_and_says_so(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let channel = NotificationChannel::factory().create().await?;
    let delivery = create!(AlertDelivery {
        notification_channel_id: Some(channel.id),
        channel_name: channel.name.clone(),
        channel_kind: channel.kind,
        event: "monitor.down",
        kind: DeliveryKind::Alert,
        status: DeliveryStatus::Queued,
        created_at: laravel::now(),
    })
    .await?;
    installation::stand_by().await?;

    app.job(SendAlert {
        channel_id: channel.id,
        alert: Alert::test(),
        delivery_id: Some(delivery.id),
    })
    .await
    .assert_succeeded();

    http.assert_nothing_sent();
    let delivery = AlertDelivery::find_or_fail(delivery.id).await?;
    assert_eq!(delivery.status, DeliveryStatus::Failed);
    assert!(delivery.error.is_some_and(|error| error.contains("not the active one")));
    assert!(logged("alert.withheld").await?);
    assert!(!logged("alert.failed").await?);

    Ok(())
}

#[laravel::test]
async fn taking_over_checks_everything_at_once_and_waits_for_heartbeats_afresh(
    app: Application,
) -> laravel::Result<()> {
    app.freeze_time();
    let queue = queue::fake();
    let website = Monitor::factory().create().await?;
    let cron = create!(Monitor::factory().push() {
        interval_seconds: 60,
        timeout_seconds: 10,
        next_check_at: laravel::now().plus(70.seconds()),
    })
    .await?;
    installation::stand_by().await?;

    app.travel(30.minutes());
    assert!(installation::activate().await?);
    monitors::dispatch_due().await?;

    queue.assert_pushed_times::<CheckMonitor>(1);
    queue.assert_pushed_where::<CheckMonitor>(|job| job.monitor_id == website.id);
    assert_eq!(
        Monitor::find_or_fail(cron.id).await?.next_check_at.as_second(),
        laravel::now().plus(70.seconds()).timestamp().as_second()
    );
    assert!(logged("installation.activated").await?);

    Ok(())
}

#[laravel::test]
async fn the_time_on_standby_is_not_downtime(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    let monitor = Monitor::factory().create().await?;
    let since = laravel::now().timestamp().as_second();
    installation::stand_by().await?;

    app.travel(30.minutes());
    installation::activate().await?;
    monitors::dispatch_due().await?;

    assert_eq!(uptime::downtime(&[monitor.id], since).await?.get(&monitor.id), None);

    Ok(())
}

#[laravel::test]
async fn a_retired_server_stops_and_remembers_where_the_installation_went(_app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    Monitor::factory().create().await?;

    assert!(installation::retire(Some("https://status.example.com".into())).await?);
    assert!(!installation::retire(None).await?);
    monitors::dispatch_due().await?;

    queue.assert_nothing_pushed();
    let retired = Installation::current().await?;
    assert_eq!(retired.role, InstallationRole::Retired);
    assert_eq!(retired.moved_to.as_deref(), Some("https://status.example.com"));
    assert!(logged("installation.retired").await?);

    installation::activate().await?;
    assert_eq!(Installation::current().await?.moved_to, None);

    Ok(())
}

#[laravel::test]
async fn people_who_are_signed_in_are_told_what_the_server_does(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    installation::retire(Some("https://new.example.com".into())).await?;

    app.get("/")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("installation.role", "retired")
        .equals("installation.moved_to", "https://new.example.com");

    app.get("/login")
        .await
        .assert_inertia()
        .equals("installation", json!(null));

    Ok(())
}

#[laravel::test]
async fn activating_asks_whether_the_other_server_has_stopped(app: Application) -> laravel::Result<()> {
    installation::stand_by().await?;

    app.command("installation:activate")
        .expects_confirmation(QUESTION, false)
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("Nothing changed.");
    assert_eq!(installation::role().await?, InstallationRole::Standby);

    app.command("installation:activate")
        .expects_confirmation(QUESTION, true)
        .await
        .assert_successful();
    assert_eq!(installation::role().await?, InstallationRole::Active);

    app.command("installation:activate")
        .await
        .assert_successful()
        .assert_error_output_contains("active already");

    Ok(())
}

#[laravel::test]
async fn retiring_takes_the_address_of_the_new_server(app: Application) -> laravel::Result<()> {
    app.command_args(["installation:retire", "--moved-to", "https://new.example.com"])
        .await
        .assert_successful()
        .assert_error_output_contains("retired");

    assert_eq!(
        Installation::current().await?.moved_to.as_deref(),
        Some("https://new.example.com")
    );

    app.command_args(["installation:activate", "--force"])
        .await
        .assert_successful();
    assert_eq!(installation::role().await?, InstallationRole::Active);

    Ok(())
}
