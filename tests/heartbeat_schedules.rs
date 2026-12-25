use app::actions::{installation, monitors};
use app::jobs::CheckMonitor;
use app::models::{CronSchedule, MaintenanceWindow, Monitor, MonitorStatus, Probe, PushProbe, User};
use laravel::model::create;
use laravel::queue;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

fn at(moment: &str) -> Timestamp {
    moment.parse().expect("the test names a real moment")
}

fn schedule(expression: &str, timezone: &str) -> CronSchedule {
    CronSchedule {
        expression: expression.into(),
        timezone: timezone.into(),
    }
}

fn upcoming(expression: &str, after: &str, count: usize) -> Vec<String> {
    schedule(expression, "Europe/Amsterdam")
        .upcoming(at(after), count)
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// A job on this schedule in Amsterdam, with an hour of grace, that nobody has heard of yet.
async fn on_schedule(expression: &str) -> laravel::Result<Monitor> {
    let probe = Probe::Push(PushProbe {
        schedule: Some(schedule(expression, "Europe/Amsterdam")),
        grace_seconds: Some(3600),
        max_run_seconds: None,
    });
    let monitor =
        create!(Monitor::factory().push() { probe, interval_seconds: 86400, retries: 0, paused: true }).await?;

    monitors::resume(&[monitor.id]).await?;

    Monitor::find_or_fail(monitor.id).await
}

async fn report(app: &Application, monitor: &Monitor, rest: &str) -> laravel::Result<Monitor> {
    app.post(format!("/api/push/{}{rest}", monitor.push_token.as_deref().unwrap()))
        .await
        .assert_ok();

    Monitor::find_or_fail(monitor.id).await
}

async fn look(app: &Application, monitor: &Monitor) -> laravel::Result<Monitor> {
    monitors::dispatch_due().await?;
    app.job(CheckMonitor { monitor_id: monitor.id })
        .await
        .assert_succeeded();

    Monitor::find_or_fail(monitor.id).await
}

#[laravel::test]
async fn a_schedule_is_read_on_the_clock_of_its_time_zone(_app: Application) {
    assert_eq!(
        upcoming("30 2 * * *", "2026-01-10T12:00:00Z", 2),
        ["2026-01-11T01:30:00Z", "2026-01-12T01:30:00Z"]
    );
    assert_eq!(
        upcoming("30 2 * * *", "2026-07-10T12:00:00Z", 1),
        ["2026-07-11T00:30:00Z"]
    );
    assert_eq!(
        upcoming("0 9 1 * *", "2026-01-10T12:00:00Z", 1),
        ["2026-02-01T08:00:00Z"]
    );
    // The moment itself is not the next one.
    assert_eq!(
        upcoming("30 2 * * *", "2026-01-11T01:30:00Z", 1),
        ["2026-01-12T01:30:00Z"]
    );
}

#[laravel::test]
async fn a_time_the_clock_skips_is_expected_once_at_the_change(_app: Application) {
    // On 29 March 2026 the clock goes from 02:00 to 03:00 at 01:00 UTC.
    assert_eq!(
        upcoming("30 2 * * *", "2026-03-27T12:00:00Z", 3),
        ["2026-03-28T01:30:00Z", "2026-03-29T01:00:00Z", "2026-03-30T00:30:00Z"]
    );
    assert_eq!(
        upcoming("0 2 * * *", "2026-03-28T12:00:00Z", 2),
        ["2026-03-29T01:00:00Z", "2026-03-30T00:00:00Z"]
    );
}

#[laravel::test]
async fn a_time_that_comes_twice_is_expected_once(_app: Application) {
    // On 25 October 2026 the clock goes from 03:00 back to 02:00 at 01:00 UTC.
    let days = ["2026-10-24T00:30:00Z", "2026-10-25T00:30:00Z", "2026-10-26T01:30:00Z"];
    assert_eq!(upcoming("30 2 * * *", "2026-10-23T12:00:00Z", 3), days);
    // Also when the first of the two is only just behind us, or the second is ahead.
    assert_eq!(upcoming("30 2 * * *", "2026-10-25T00:30:00Z", 1), days[2..]);
    assert_eq!(upcoming("30 2 * * *", "2026-10-25T01:10:00Z", 1), days[2..]);
}

#[laravel::test]
async fn a_schedule_through_the_day_follows_the_clock_as_it_goes(_app: Application) {
    assert_eq!(
        upcoming("0 * * * *", "2026-03-29T00:10:00Z", 3),
        ["2026-03-29T01:00:00Z", "2026-03-29T02:00:00Z", "2026-03-29T03:00:00Z"]
    );
    assert_eq!(
        upcoming("*/30 * * * *", "2026-10-25T00:10:00Z", 4),
        [
            "2026-10-25T00:30:00Z",
            "2026-10-25T01:00:00Z",
            "2026-10-25T01:30:00Z",
            "2026-10-25T02:00:00Z"
        ]
    );
}

#[laravel::test]
async fn a_schedule_that_cannot_work_is_refused(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let form = |expression: &str, timezone: &str| {
        json!({
            "name": "Backup",
            "kind": "push",
            "interval_seconds": 86400,
            "timeout_seconds": 10,
            "grace_seconds": 3600,
            "cron_expression": expression,
            "cron_timezone": timezone,
        })
    };

    for (expression, timezone, field) in [
        ("0 0 31 2 *", "UTC", "cron_expression"),
        ("0 3 * *", "UTC", "cron_expression"),
        ("0 3 * * * UTC", "UTC", "cron_expression"),
        ("61 3 * * *", "UTC", "cron_expression"),
        ("every night", "UTC", "cron_expression"),
        ("", "UTC", "cron_expression"),
        ("0 3 * * *", "Europe/Atlantis", "cron_timezone"),
        ("0 3 * * *", "", "cron_timezone"),
    ] {
        app.post("/monitors")
            .acting_as(&admin)
            .json(form(expression, timezone))
            .await
            .assert_unprocessable()
            .assert_invalid(&[field]);
    }

    app.post("/monitors")
        .acting_as(&admin)
        .json(form("0 3 * * 1-5", "Europe/Amsterdam"))
        .await
        .assert_redirect();
    let monitor = Monitor::query().first_or_fail().await?;
    app.get(format!("/monitors/{}/edit", monitor.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("monitor.cron_expression", "0 3 * * 1-5")
        .equals("monitor.cron_timezone", "Europe/Amsterdam");

    // The form shows what is being typed before it is saved.
    app.travel_to(at("2026-01-10T12:00:00Z"));
    let preview = "/heartbeat-schedules/preview?timezone=Europe/Amsterdam&expression=";
    app.get(format!("{preview}0%203%20*%20*%20*"))
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_exact_json(json!({
            "upcoming": ["2026-01-11T02:00:00Z", "2026-01-12T02:00:00Z", "2026-01-13T02:00:00Z"],
            "problem": null,
        }));
    app.get(format!("{preview}0%200%2031%202%20*"))
        .acting_as(&admin)
        .await
        .assert_exact_json(json!({ "upcoming": [], "problem": "The schedule names a moment that never comes." }));
    app.get(preview).acting_as(&viewer).await.assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn silence_counts_an_hour_after_the_scheduled_time(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    app.travel_to(at("2026-01-10T12:00:00Z"));
    let monitor = on_schedule("0 3 * * *").await?;
    assert_eq!(monitor.expected_at, Some(at("2026-01-11T02:00:00Z")));

    app.travel_to(at("2026-01-11T02:20:00Z"));
    let monitor = report(&app, &monitor, "").await?;
    assert_eq!(monitor.expected_at, Some(at("2026-01-12T02:00:00Z")));

    app.travel_to(at("2026-01-12T02:59:00Z"));
    assert_eq!(look(&app, &monitor).await?.status, MonitorStatus::Up);
    app.travel_to(at("2026-01-12T03:00:00Z"));
    let monitor = look(&app, &monitor).await?;
    assert_eq!(monitor.status, MonitorStatus::Down);
    assert_eq!(monitor.expected_at, Some(at("2026-01-13T02:00:00Z")));

    // After a long stretch in which nobody looked, the next time is ahead and not one that has been.
    app.travel_to(at("2026-01-20T12:00:00Z"));
    assert_eq!(
        look(&app, &monitor).await?.expected_at,
        Some(at("2026-01-21T02:00:00Z"))
    );

    Ok(())
}

#[laravel::test]
async fn a_job_that_is_a_little_early_is_not_expected_again(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    app.travel_to(at("2026-01-10T12:00:00Z"));
    let nightly = on_schedule("0 3 * * *").await?;
    let hourly = on_schedule("0 * * * *").await?;

    app.travel_to(at("2026-01-11T01:59:30Z"));
    assert_eq!(
        report(&app, &nightly, "").await?.expected_at,
        Some(at("2026-01-12T02:00:00Z"))
    );

    // Well before its time is a run of its own, and so is one nearer to the time before.
    let nightly = on_schedule("0 3 * * *").await?;
    app.travel_to(at("2026-01-11T22:00:00Z"));
    assert_eq!(
        report(&app, &nightly, "").await?.expected_at,
        Some(at("2026-01-12T02:00:00Z"))
    );
    report(&app, &hourly, "").await?;
    app.travel_to(at("2026-01-11T22:20:00Z"));
    assert_eq!(
        report(&app, &hourly, "").await?.expected_at,
        Some(at("2026-01-11T23:00:00Z"))
    );
    app.travel_to(at("2026-01-11T22:59:00Z"));
    assert_eq!(
        report(&app, &hourly, "").await?.expected_at,
        Some(at("2026-01-12T00:00:00Z"))
    );

    Ok(())
}

#[laravel::test]
async fn a_scheduled_run_that_does_not_finish_is_told_by_its_own_clock(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    app.travel_to(at("2026-07-10T12:00:00Z"));
    let monitor = on_schedule("0 3 * * *").await?;

    app.travel_to(at("2026-07-11T00:59:59Z"));
    report(&app, &monitor, "/start").await?;
    app.travel_to(at("2026-07-11T02:00:00Z"));
    let monitor = look(&app, &monitor).await?;

    assert_eq!(monitor.status, MonitorStatus::Down);
    assert_eq!(monitor.expected_at, Some(at("2026-07-12T01:00:00Z")));
    app.assert_database_has(
        "check_results",
        json!({ "message": "Started at 02:59 CEST but did not finish" }),
    )
    .await;

    Ok(())
}

#[laravel::test]
async fn maintenance_and_activation_wait_for_the_next_scheduled_time(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    app.travel_to(at("2026-01-10T12:00:00Z"));
    let monitor = on_schedule("0 3 * * *").await?;
    let window = create!(MaintenanceWindow::factory() {
        starts_at: at("2026-01-11T01:00:00Z"),
        ends_at: at("2026-01-11T04:00:00Z"),
    })
    .await?;
    window.monitors().attach(&monitor).await?;

    app.travel_to(at("2026-01-11T04:01:00Z"));
    let monitor = look(&app, &monitor).await?;
    assert_eq!(monitor.status, MonitorStatus::Pending);
    assert_eq!(monitor.expected_at, Some(at("2026-01-12T02:00:00Z")));

    installation::retire(None).await?;
    app.travel_to(at("2026-01-15T12:00:00Z"));
    installation::activate().await?;
    assert_eq!(
        Monitor::find_or_fail(monitor.id).await?.expected_at,
        Some(at("2026-01-16T02:00:00Z"))
    );

    Ok(())
}
