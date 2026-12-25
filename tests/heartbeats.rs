use app::actions::monitors;
use app::jobs::CheckMonitor;
use app::models::{Monitor, MonitorStatus, Probe, PushProbe, User};
use laravel::model::create;
use laravel::queue;
use laravel::testing::prelude::*;
use serde_json::Value;

#[laravel::test]
async fn a_heartbeat_marks_a_push_monitor_up(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let monitor = create!(Monitor::factory().push() {
        interval_seconds: 60,
        timeout_seconds: 10,
    })
    .await?;
    let token = monitor.push_token.clone().unwrap();

    app.post(format!("/api/push/{token}")).await.assert_ok();

    let monitor = Monitor::find_or_fail(monitor.id).await?;
    assert_eq!(monitor.status, MonitorStatus::Up);
    assert_eq!(
        monitor.next_check_at.as_second(),
        laravel::now().plus(70.seconds()).timestamp().as_second()
    );
    app.assert_database_has("check_results", json!({ "monitor_id": monitor.id, "up": true }))
        .await;

    Ok(())
}

#[laravel::test]
async fn a_plain_get_counts_as_a_heartbeat(app: Application) -> laravel::Result<()> {
    let monitor = Monitor::factory().push().create().await?;
    let token = monitor.push_token.clone().unwrap();

    app.get(format!("/api/push/{token}")).await.assert_ok();

    assert_eq!(Monitor::find_or_fail(monitor.id).await?.status, MonitorStatus::Up);

    Ok(())
}

#[laravel::test]
async fn an_unknown_token_is_rejected(app: Application) {
    app.post("/api/push/unknown").await.assert_not_found();
}

fn push_form() -> Value {
    json!({
        "name": "Nightly backup",
        "kind": "push",
        "interval_seconds": 86400,
        "timeout_seconds": 10,
        "grace_seconds": 3600,
        "retries": 2,
    })
}

#[laravel::test]
async fn a_missed_daily_job_alerts_the_same_day(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let admin = User::factory().create().await?;
    // The form sends the two retries every other kind starts with, without showing them for a push monitor.
    app.post("/monitors")
        .acting_as(&admin)
        .json(push_form())
        .await
        .assert_redirect();
    let monitor = Monitor::query().first_or_fail().await?;
    app.post(format!("/api/push/{}", monitor.push_token.clone().unwrap()))
        .await
        .assert_ok();

    app.travel(25.hours());
    monitors::dispatch_due().await?;
    app.job(CheckMonitor { monitor_id: monitor.id })
        .await
        .assert_succeeded();

    assert_eq!(Monitor::find_or_fail(monitor.id).await?.status, MonitorStatus::Down);

    Ok(())
}

/// A daily job with an hour of grace that reported in just now, alerting after this many failures in a row.
async fn daily(app: &Application, alert_after: i32) -> laravel::Result<Monitor> {
    let monitor = create!(Monitor::factory().push() {
        probe: Probe::Push(PushProbe { grace_seconds: Some(3600) }),
        interval_seconds: 86400,
        retries: alert_after - 1,
    })
    .await?;
    app.post(format!("/api/push/{}", monitor.push_token.clone().unwrap()))
        .await
        .assert_ok();

    Monitor::find_or_fail(monitor.id).await
}

/// Lets the scheduler and the queue do what they do at this moment.
async fn look(app: &Application, monitor: &Monitor) -> laravel::Result<Monitor> {
    monitors::dispatch_due().await?;
    app.job(CheckMonitor { monitor_id: monitor.id })
        .await
        .assert_succeeded();

    Monitor::find_or_fail(monitor.id).await
}

#[laravel::test]
async fn silence_counts_once_the_grace_period_is_over(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let _queue = queue::fake();
    let monitor = daily(&app, 1).await?;

    app.travel(24.hours().minutes(59));
    assert_eq!(look(&app, &monitor).await?.status, MonitorStatus::Up);

    app.travel(1.minutes());
    assert_eq!(look(&app, &monitor).await?.status, MonitorStatus::Down);
    app.assert_database_has(
        "incidents",
        json!({ "monitor_id": monitor.id, "cause": "No heartbeat received" }),
    )
    .await;

    Ok(())
}

#[laravel::test]
async fn the_number_of_failures_in_a_row_is_a_choice(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let _queue = queue::fake();
    let monitor = daily(&app, 3).await?;

    app.travel(25.hours());
    assert_eq!(look(&app, &monitor).await?.consecutive_failures, 1);
    // Each missed day counts once, however often someone looks.
    assert_eq!(look(&app, &monitor).await?.consecutive_failures, 1);

    app.travel(24.hours());
    let monitor = look(&app, &monitor).await?;
    assert_eq!(monitor.consecutive_failures, 2);
    assert_eq!(monitor.status, MonitorStatus::Up);

    app.travel(24.hours());
    assert_eq!(look(&app, &monitor).await?.status, MonitorStatus::Down);

    Ok(())
}

#[laravel::test]
async fn a_missed_deadline_is_handed_out_once_and_again_when_the_job_got_lost(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let queue = queue::fake();
    daily(&app, 1).await?;

    app.travel(25.hours());
    monitors::dispatch_due().await?;
    monitors::dispatch_due().await?;
    queue.assert_pushed_times::<CheckMonitor>(1);

    app.travel(6.minutes());
    monitors::dispatch_due().await?;
    queue.assert_pushed_times::<CheckMonitor>(2);

    Ok(())
}

#[laravel::test]
async fn a_heartbeat_between_the_deadline_and_the_check_still_counts(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let _queue = queue::fake();
    let monitor = daily(&app, 1).await?;

    app.travel(25.hours());
    monitors::dispatch_due().await?;
    app.post(format!("/api/push/{}", monitor.push_token.clone().unwrap()))
        .await
        .assert_ok();
    app.job(CheckMonitor { monitor_id: monitor.id })
        .await
        .assert_succeeded();

    assert_eq!(Monitor::find_or_fail(monitor.id).await?.status, MonitorStatus::Up);
    app.assert_database_count("incidents", 0).await;

    Ok(())
}

#[laravel::test]
async fn checking_or_resuming_a_push_monitor_does_not_count_as_silence(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let admin = User::factory().create().await?;
    let monitor = daily(&app, 1).await?;
    let url = format!("/monitors/{}", monitor.id);

    // Without a queue fake these jobs run right away.
    app.post(format!("{url}/checks"))
        .acting_as(&admin)
        .await
        .assert_redirect();
    app.assert_database_count("check_results", 1).await;

    app.post(format!("{url}/pause"))
        .acting_as(&admin)
        .await
        .assert_redirect();
    app.travel(72.hours());
    app.delete(format!("{url}/pause"))
        .acting_as(&admin)
        .await
        .assert_redirect();
    let monitor = look(&app, &monitor).await?;

    assert_eq!(monitor.status, MonitorStatus::Up);
    assert!(!monitor.paused);
    assert_eq!(monitor.next_check_at, laravel::now().plus(25.hours()).timestamp());

    Ok(())
}

#[laravel::test]
async fn a_push_monitor_may_run_monthly_with_a_day_of_grace(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let mut form = push_form();
    form["interval_seconds"] = json!(31 * 86400);
    form["grace_seconds"] = json!(86400);
    form["alert_after"] = json!(3);

    app.post("/monitors")
        .acting_as(&admin)
        .json(&form)
        .await
        .assert_redirect();
    let monitor = Monitor::query().first_or_fail().await?;
    assert_eq!(monitor.interval_seconds, 31 * 86400);
    assert_eq!(monitor.retries, 2);
    assert_eq!(
        *monitor.probe,
        Probe::Push(PushProbe {
            grace_seconds: Some(86400)
        })
    );

    app.get(format!("/monitors/{}/edit", monitor.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("monitor.grace_seconds", 86400)
        .equals("monitor.alert_after", 3);

    for (field, value) in [
        ("grace_seconds", 86401),
        ("grace_seconds", 59),
        ("interval_seconds", 32 * 86400),
        ("alert_after", 0),
    ] {
        let mut form = form.clone();
        form[field] = json!(value);
        app.post("/monitors")
            .acting_as(&admin)
            .json(&form)
            .await
            .assert_unprocessable()
            .assert_invalid(&[field]);
    }

    // Everything else is still checked at least once a day.
    form["kind"] = json!("ping");
    form["host"] = json!("10.0.0.1");
    app.post("/monitors")
        .acting_as(&admin)
        .json(&form)
        .await
        .assert_unprocessable()
        .assert_invalid(&["interval_seconds"]);

    Ok(())
}
