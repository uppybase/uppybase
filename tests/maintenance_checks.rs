use app::actions::monitors;
use app::events::MonitorStatusChanged;
use app::jobs::CheckMonitor;
use app::models::{
    CronSchedule, Frequency, MaintenanceWindow, Monitor, MonitorStatus, Probe, PushProbe, Recurrence, StatusPage, User,
};
use laravel::http::client;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::{event, queue};

#[laravel::test]
async fn monitors_under_maintenance_are_not_queued(_app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    let covered = Monitor::factory().create().await?;
    let other = Monitor::factory().create().await?;
    let window = MaintenanceWindow::factory().create().await?;
    window.monitors().attach(&covered).await?;

    monitors::dispatch_due().await?;

    queue.assert_pushed_times::<CheckMonitor>(1);
    queue.assert_pushed_where::<CheckMonitor>(|job| job.monitor_id == other.id);

    Ok(())
}

#[laravel::test]
async fn a_window_over_all_monitors_covers_every_monitor(_app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    Monitor::factory().count(2).create().await?;
    MaintenanceWindow::factory().covering_all().create().await?;

    monitors::dispatch_due().await?;

    queue.assert_nothing_pushed();

    Ok(())
}

#[laravel::test]
async fn upcoming_and_past_windows_do_not_hold_checks_back(_app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    let monitor = Monitor::factory().create().await?;
    let upcoming = create!(MaintenanceWindow::factory() {
        starts_at: laravel::now().plus(1.hour()),
        ends_at: laravel::now().plus(2.hours()),
    })
    .await?;
    let past = create!(MaintenanceWindow::factory() {
        starts_at: laravel::now().minus(2.hours()),
        ends_at: laravel::now().minus(1.hour()),
    })
    .await?;
    upcoming.monitors().attach(&monitor).await?;
    past.monitors().attach(&monitor).await?;

    monitors::dispatch_due().await?;

    queue.assert_pushed_where::<CheckMonitor>(|job| job.monitor_id == monitor.id);

    Ok(())
}

#[laravel::test]
async fn a_monitor_is_checked_right_after_its_window_ends(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    let monitor = create!(Monitor::factory() {
        interval_seconds: 3600,
        next_check_at: laravel::now().plus(45.minutes()),
    })
    .await?;
    let window = create!(MaintenanceWindow::factory() {
        starts_at: laravel::now().minus(5.minutes()),
        ends_at: laravel::now().plus(10.minutes()),
    })
    .await?;
    window.monitors().attach(&monitor).await?;

    monitors::dispatch_due().await?;
    queue.assert_nothing_pushed();

    app.travel(10.minutes());
    monitors::dispatch_due().await?;
    queue.assert_pushed_where::<CheckMonitor>(|job| job.monitor_id == monitor.id);

    Ok(())
}

#[laravel::test]
async fn a_check_during_maintenance_records_nothing_and_alerts_nobody(app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let _http = client::fake().with("example.com/health", 503);
    let monitor = create!(Monitor::factory() { status: MonitorStatus::Up }).await?;
    MaintenanceWindow::factory().covering_all().create().await?;

    app.job(CheckMonitor { monitor_id: monitor.id })
        .await
        .assert_succeeded();

    assert_eq!(Monitor::find_or_fail(monitor.id).await?.status, MonitorStatus::Up);
    app.assert_database_count("check_results", 0).await;
    app.assert_database_count("incidents", 0).await;
    events.assert_not_dispatched::<MonitorStatusChanged>();

    Ok(())
}

#[laravel::test]
async fn a_monitor_that_is_still_down_after_maintenance_keeps_its_incident(app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let _http = client::fake().with("example.com/health", 503);
    let monitor = create!(Monitor::factory() { status: MonitorStatus::Up }).await?;

    app.job(CheckMonitor { monitor_id: monitor.id })
        .await
        .assert_succeeded();
    events.assert_dispatched_times::<MonitorStatusChanged>(1);

    create!(MaintenanceWindow::factory().covering_all() {
        starts_at: laravel::now(),
        ends_at: laravel::now().plus(30.minutes()),
    })
    .await?;
    app.travel(31.minutes());

    app.job(CheckMonitor { monitor_id: monitor.id })
        .await
        .assert_succeeded();

    assert_eq!(Monitor::find_or_fail(monitor.id).await?.status, MonitorStatus::Down);
    app.assert_database_count("incidents", 1).await;
    events.assert_dispatched_times::<MonitorStatusChanged>(1);

    Ok(())
}

#[laravel::test]
async fn heartbeats_during_maintenance_are_accepted_but_not_recorded(app: Application) -> laravel::Result<()> {
    let monitor = Monitor::factory().push().create().await?;
    let token = monitor.push_token.clone().unwrap();
    MaintenanceWindow::factory().covering_all().create().await?;

    app.post(format!("/api/push/{token}")).await.assert_ok();

    app.assert_database_count("check_results", 0).await;

    Ok(())
}

#[laravel::test]
async fn a_push_monitor_gets_a_full_grace_period_after_maintenance(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let monitor = create!(Monitor::factory().push() {
        interval_seconds: 60,
        timeout_seconds: 10,
    })
    .await?;
    let window = create!(MaintenanceWindow::factory() {
        starts_at: laravel::now().minus(1.hour()),
        ends_at: laravel::now().minus(5.seconds()),
    })
    .await?;
    window.monitors().attach(&monitor).await?;

    app.job(CheckMonitor { monitor_id: monitor.id })
        .await
        .assert_succeeded();

    let monitor = Monitor::find_or_fail(monitor.id).await?;
    assert_eq!(monitor.status, MonitorStatus::Pending);
    assert_eq!(monitor.next_check_at, window.ends_at.checked_add(70.seconds())?);
    app.assert_database_count("check_results", 0).await;

    app.travel(66.seconds());
    app.job(CheckMonitor { monitor_id: monitor.id })
        .await
        .assert_succeeded();

    assert_eq!(Monitor::find_or_fail(monitor.id).await?.status, MonitorStatus::Down);

    Ok(())
}

fn nightly() -> Recurrence {
    Recurrence {
        frequency: Frequency::Daily,
        start_time: "02:00".parse().unwrap(),
        duration_minutes: 60,
        timezone: "UTC".into(),
        until: None,
    }
}

fn at(timestamp: &str) -> Timestamp {
    timestamp.parse().unwrap()
}

#[laravel::test]
async fn a_recurring_window_holds_checks_back_during_every_occurrence(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    app.travel_to(at("2027-01-05T02:15:00Z"));
    let monitor = Monitor::factory().create().await?;
    let window = MaintenanceWindow::factory().repeating(nightly()).create().await?;
    window.monitors().attach(&monitor).await?;

    monitors::dispatch_due().await?;
    queue.assert_nothing_pushed();

    app.travel_to(at("2027-01-05T03:00:00Z"));
    monitors::dispatch_due().await?;
    queue.assert_pushed_times::<CheckMonitor>(1);

    app.travel_to(at("2027-01-06T02:30:00Z"));
    monitors::dispatch_due().await?;
    queue.assert_pushed_times::<CheckMonitor>(1);

    app.travel_to(at("2027-01-06T03:00:00Z"));
    monitors::dispatch_due().await?;
    queue.assert_pushed_times::<CheckMonitor>(2);

    Ok(())
}

#[laravel::test]
async fn a_check_during_a_recurring_window_records_nothing_and_alerts_nobody(app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let _http = client::fake().with("example.com/health", 503);
    app.travel_to(at("2027-01-05T12:00:00Z"));
    let monitor = create!(Monitor::factory() { status: MonitorStatus::Up }).await?;
    MaintenanceWindow::factory()
        .covering_all()
        .repeating(nightly())
        .create()
        .await?;

    app.travel_to(at("2027-01-08T02:59:00Z"));
    app.job(CheckMonitor { monitor_id: monitor.id })
        .await
        .assert_succeeded();

    assert_eq!(Monitor::find_or_fail(monitor.id).await?.status, MonitorStatus::Up);
    app.assert_database_count("check_results", 0).await;
    app.assert_database_count("incidents", 0).await;
    events.assert_not_dispatched::<MonitorStatusChanged>();

    app.travel_to(at("2027-01-08T03:00:00Z"));
    app.job(CheckMonitor { monitor_id: monitor.id })
        .await
        .assert_succeeded();

    assert_eq!(Monitor::find_or_fail(monitor.id).await?.status, MonitorStatus::Down);
    events.assert_dispatched_times::<MonitorStatusChanged>(1);

    Ok(())
}

#[laravel::test]
async fn a_push_monitor_gets_a_full_grace_period_after_a_recurring_window(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2027-01-05T12:00:00Z"));
    let monitor = create!(Monitor::factory().push() {
        interval_seconds: 60,
        timeout_seconds: 10,
    })
    .await?;
    let window = MaintenanceWindow::factory().repeating(nightly()).create().await?;
    window.monitors().attach(&monitor).await?;

    app.travel_to(at("2027-01-07T03:00:05Z"));
    app.job(CheckMonitor { monitor_id: monitor.id })
        .await
        .assert_succeeded();

    let monitor = Monitor::find_or_fail(monitor.id).await?;
    assert_eq!(monitor.status, MonitorStatus::Pending);
    assert_eq!(monitor.next_check_at, at("2027-01-07T03:01:10Z"));
    app.assert_database_count("check_results", 0).await;

    Ok(())
}

#[laravel::test]
async fn a_recurring_window_shows_its_occurrence_on_the_dashboard_and_status_page(
    app: Application,
) -> laravel::Result<()> {
    app.travel_to(at("2027-01-05T12:00:00Z"));
    let viewer = User::factory().viewer().create().await?;
    let page = create!(StatusPage::factory() { slug: "acme" }).await?;
    let monitor = create!(Monitor::factory() { name: "API", status: MonitorStatus::Up }).await?;
    page.monitors().attach(&monitor).await?;
    let window = create!(MaintenanceWindow::factory().repeating(nightly()) { title: "Nightly backup" }).await?;
    window.monitors().attach(&monitor).await?;

    app.travel_to(at("2027-01-07T02:10:00Z"));

    app.get(format!("/monitors/{}", monitor.id))
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("monitor.maintenance", true)
        .equals("maintenance.0.active", true)
        .equals("maintenance.0.starts_at", "2027-01-07T02:00:00Z")
        .equals("maintenance.0.recurrence.frequency", "daily");

    app.get("/status/acme")
        .await
        .assert_inertia()
        .equals("status.overall", "maintenance")
        .equals("status.maintenance.0.title", "Nightly backup")
        .equals("status.maintenance.0.active", true)
        .equals("status.maintenance.0.ends_at", "2027-01-07T03:00:00Z");

    Ok(())
}

#[laravel::test]
async fn finishing_one_off_work_early_ends_the_window_and_checks_its_monitors_again(
    app: Application,
) -> laravel::Result<()> {
    let queue = queue::fake();
    app.freeze_second();
    let admin = create!(User::factory() { name: "Dylan" }).await?;
    let viewer = User::factory().viewer().create().await?;
    let monitor = Monitor::factory().create().await?;
    let window = MaintenanceWindow::factory().create().await?;
    window.monitors().attach(&monitor).await?;
    let url = format!("/maintenance/{}/completion", window.id);

    monitors::dispatch_due().await?;
    queue.assert_nothing_pushed();

    app.post(&url).acting_as(&viewer).await.assert_forbidden();
    app.post(&url)
        .acting_as(&admin)
        .from("/maintenance")
        .await
        .assert_redirect_to("/maintenance");

    assert_eq!(
        MaintenanceWindow::find_or_fail(window.id).await?.ends_at,
        laravel::now().timestamp()
    );
    monitors::dispatch_due().await?;
    queue.assert_pushed_times::<CheckMonitor>(1);

    app.get("/maintenance?past=true")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("past.data.0.state", "past");
    app.assert_database_has(
        "log_entries",
        json!({ "event": "maintenance.finished", "actor_name": "Dylan", "subject_name": window.title }),
    )
    .await;

    Ok(())
}

#[laravel::test]
async fn finishing_a_recurring_window_ends_only_the_occurrence_in_progress(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    app.travel_to(at("2027-01-05T02:15:00Z"));
    let admin = User::factory().create().await?;
    let monitor = Monitor::factory().create().await?;
    let window = MaintenanceWindow::factory().repeating(nightly()).create().await?;
    window.monitors().attach(&monitor).await?;

    app.post(format!("/maintenance/{}/completion", window.id))
        .acting_as(&admin)
        .from("/maintenance")
        .await
        .assert_redirect_to("/maintenance");

    monitors::dispatch_due().await?;
    queue.assert_pushed_times::<CheckMonitor>(1);
    app.get("/maintenance")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("windows.0.state", "upcoming")
        .equals("windows.0.next.starts_at", json!(at("2027-01-06T02:00:00Z")));

    // The rest of the hour it would have run counts as after the maintenance, from the moment it was finished.
    app.travel_to(at("2027-01-05T02:40:00Z"));
    let window = MaintenanceWindow::find_or_fail(window.id).await?;
    assert!(!window.is_active());
    assert_eq!(
        window.last_ended(laravel::now().timestamp()),
        Some(at("2027-01-05T02:15:00Z"))
    );

    app.travel_to(at("2027-01-06T02:30:00Z"));
    monitors::dispatch_due().await?;
    queue.assert_pushed_times::<CheckMonitor>(1);

    Ok(())
}

#[laravel::test]
async fn work_that_takes_longer_gets_a_later_end_while_it_is_in_progress(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let admin = create!(User::factory() { name: "Dylan" }).await?;
    let viewer = User::factory().viewer().create().await?;
    let window = MaintenanceWindow::factory().create().await?;
    let url = format!("/maintenance/{}/extension", window.id);

    app.post(&url)
        .acting_as(&viewer)
        .json(json!({ "minutes": 30 }))
        .await
        .assert_forbidden();
    app.post(&url)
        .acting_as(&admin)
        .json(json!({ "minutes": 0 }))
        .await
        .assert_invalid(&["minutes"]);
    app.post(&url)
        .acting_as(&admin)
        .from("/maintenance")
        .json(json!({ "minutes": 30 }))
        .await
        .assert_redirect_to("/maintenance");

    let extended = MaintenanceWindow::find_or_fail(window.id).await?;
    assert_eq!(extended.ends_at, window.ends_at + 30.minutes());
    app.assert_database_has(
        "log_entries",
        json!({ "event": "maintenance.extended", "actor_name": "Dylan", "subject_name": window.title }),
    )
    .await;

    // Once the work is over there is nothing left to stretch.
    app.travel_to(extended.ends_at + 1.minutes());
    app.post(&url)
        .acting_as(&admin)
        .from("/maintenance")
        .json(json!({ "minutes": 30 }))
        .await
        .assert_redirect_to("/maintenance");
    assert_eq!(
        MaintenanceWindow::find_or_fail(window.id).await?.ends_at,
        extended.ends_at
    );

    Ok(())
}

#[laravel::test]
async fn a_run_that_ended_during_maintenance_is_not_held_against_the_job(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let _queue = queue::fake();
    let monitor = create!(Monitor::factory().push() {
        probe: Probe::Push(PushProbe {
            max_run_seconds: Some(3600),
            ..PushProbe::default()
        }),
        interval_seconds: 86400,
        retries: 0,
    })
    .await?;
    let token = monitor.push_token.clone().unwrap();
    app.post(format!("/api/push/{token}/start")).await.assert_ok();
    let window = create!(MaintenanceWindow::factory() {
        starts_at: laravel::now().plus(10.minutes()),
        ends_at: laravel::now().plus(40.minutes()),
    })
    .await?;
    window.monitors().attach(&monitor).await?;

    app.travel(20.minutes());
    app.post(format!("/api/push/{token}/fail")).await.assert_ok();
    app.assert_database_count("check_results", 0).await;

    app.travel(50.minutes());
    monitors::dispatch_due().await?;
    app.job(CheckMonitor { monitor_id: monitor.id })
        .await
        .assert_succeeded();

    app.assert_database_count("check_results", 0).await;
    let monitor = Monitor::find_or_fail(monitor.id).await?;
    assert_eq!(monitor.run_started_at, None);
    assert!(monitor.next_check_at > laravel::now().plus(23.hours()).timestamp());

    Ok(())
}

/// A job that runs once a day at noon and may be an hour late, and last did so on January 5th.
async fn at_noon(app: &Application, schedule: Option<CronSchedule>) -> laravel::Result<Monitor> {
    app.travel_to(at("2027-01-05T12:00:00Z"));
    let monitor = create!(Monitor::factory().push() {
        probe: Probe::Push(PushProbe {
            schedule,
            grace_seconds: Some(3600),
            max_run_seconds: Some(7200),
        }),
        interval_seconds: 86400,
        retries: 0,
    })
    .await?;
    report(app, &monitor, "").await;

    Ok(monitor)
}

async fn report(app: &Application, monitor: &Monitor, signal: &str) {
    app.post(format!("/api/push/{}{signal}", monitor.push_token.clone().unwrap()))
        .await
        .assert_ok();
}

async fn every_day(start: &str, minutes: i32) -> laravel::Result<MaintenanceWindow> {
    let window = Recurrence {
        start_time: start.parse().unwrap(),
        duration_minutes: minutes,
        ..nightly()
    };

    MaintenanceWindow::factory()
        .covering_all()
        .repeating(window)
        .create()
        .await
}

/// Lets the scheduler and the worker do their work every five minutes until this moment.
async fn watch(app: &Application, monitor: &Monitor, until: &str) -> laravel::Result<MonitorStatus> {
    while laravel::now().timestamp() < at(until) {
        app.travel(5.minutes());
        monitors::dispatch_due().await?;
    }

    Ok(Monitor::find_or_fail(monitor.id).await?.status)
}

#[laravel::test]
async fn maintenance_every_day_before_a_daily_job_does_not_hide_that_it_stopped(
    app: Application,
) -> laravel::Result<()> {
    let monitor = at_noon(&app, None).await?;
    every_day("11:30", 5).await?;

    assert_eq!(watch(&app, &monitor, "2027-01-06T12:55:00Z").await?, MonitorStatus::Up);
    assert_eq!(
        watch(&app, &monitor, "2027-01-06T13:05:00Z").await?,
        MonitorStatus::Down
    );

    Ok(())
}

#[laravel::test]
async fn maintenance_every_day_at_the_moment_a_job_runs_excuses_it_once(app: Application) -> laravel::Result<()> {
    let noon = CronSchedule {
        expression: "0 12 * * *".into(),
        timezone: "UTC".into(),
    };

    for schedule in [None, Some(noon)] {
        MaintenanceWindow::query().delete().await?;
        let monitor = at_noon(&app, schedule).await?;
        every_day("11:55", 10).await?;

        // The work may be why it did not run...
        assert_eq!(watch(&app, &monitor, "2027-01-07T11:50:00Z").await?, MonitorStatus::Up);
        // ...but not every day.
        assert_eq!(
            watch(&app, &monitor, "2027-01-07T13:10:00Z").await?,
            MonitorStatus::Down
        );
    }

    Ok(())
}

#[laravel::test]
async fn a_job_that_reports_during_maintenance_every_day_is_not_missed(app: Application) -> laravel::Result<()> {
    let monitor = at_noon(&app, None).await?;
    every_day("11:55", 10).await?;

    for day in 6..=9 {
        watch(&app, &monitor, &format!("2027-01-{day:02}T12:00:00Z")).await?;
        report(&app, &monitor, "").await;
        assert_eq!(
            watch(&app, &monitor, &format!("2027-01-{day:02}T14:00:00Z")).await?,
            MonitorStatus::Up
        );
    }
    app.assert_database_count("check_results", 1).await;

    // Then it stops, and the last time it was heard of still counts.
    assert_eq!(watch(&app, &monitor, "2027-01-10T11:50:00Z").await?, MonitorStatus::Up);
    assert_eq!(
        watch(&app, &monitor, "2027-01-11T13:10:00Z").await?,
        MonitorStatus::Down
    );

    Ok(())
}

#[laravel::test]
async fn deploys_that_follow_each_other_within_the_grace_period_do_not_hide_a_job(
    app: Application,
) -> laravel::Result<()> {
    let monitor = at_noon(&app, None).await?;
    for hour in 0..24 {
        every_day(&format!("{hour:02}:55"), 10).await?;
    }

    assert_eq!(watch(&app, &monitor, "2027-01-07T11:50:00Z").await?, MonitorStatus::Up);
    assert_eq!(
        watch(&app, &monitor, "2027-01-07T13:15:00Z").await?,
        MonitorStatus::Down
    );

    Ok(())
}

#[laravel::test]
async fn a_run_that_hangs_through_maintenance_every_day_is_noticed(app: Application) -> laravel::Result<()> {
    let monitor = at_noon(&app, None).await?;
    every_day("12:30", 10).await?;

    // The work may have broken this run off.
    watch(&app, &monitor, "2027-01-06T12:00:00Z").await?;
    report(&app, &monitor, "/start").await;
    assert_eq!(watch(&app, &monitor, "2027-01-07T12:00:00Z").await?, MonitorStatus::Up);

    report(&app, &monitor, "/start").await;
    assert_eq!(watch(&app, &monitor, "2027-01-07T13:55:00Z").await?, MonitorStatus::Up);
    assert_eq!(
        watch(&app, &monitor, "2027-01-07T14:05:00Z").await?,
        MonitorStatus::Down
    );

    Ok(())
}
