use app::actions::monitors;
use app::jobs::CheckMonitor;
use app::models::{
    ApiAccess, ApiKey, CheckResult, Incident, LogEntry, Monitor, MonitorStatus, NotificationChannel, Probe, PushProbe,
    StatusPage, User,
};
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
        probe: Probe::Push(PushProbe {
            grace_seconds: Some(3600),
            max_run_seconds: Some(7200),
            ..PushProbe::default()
        }),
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

    app.travel(16.minutes());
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
    form["max_run_seconds"] = json!(604800);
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
            grace_seconds: Some(86400),
            max_run_seconds: Some(604800),
            ..PushProbe::default()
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
        ("max_run_seconds", 604801),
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

fn push_url(monitor: &Monitor, rest: &str) -> String {
    format!("/api/push/{}{rest}", monitor.push_token.as_deref().unwrap())
}

async fn latest(monitor: &Monitor) -> laravel::Result<CheckResult> {
    monitor
        .check_results()
        .order_by(CheckResult::id.desc())
        .first_or_fail()
        .await
}

#[laravel::test]
async fn a_reported_failure_alerts_at_once(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let _queue = queue::fake();

    for (rest, cause) in [
        ("/fail", "Reported a failure"),
        ("/2", "Reported a failure (exit code 2)"),
        ("/fail?msg=Disk%20full", "Disk full"),
        ("?status=down&msg=No%20route&ping=", "No route"),
        ("?status=down", "Reported a failure"),
    ] {
        let monitor = daily(&app, 1).await?;

        app.get(push_url(&monitor, rest)).await.assert_ok();

        let monitor = Monitor::find_or_fail(monitor.id).await?;
        assert_eq!(monitor.status, MonitorStatus::Down, "{rest}");
        // The next run is still expected in time.
        assert_eq!(monitor.next_check_at, laravel::now().plus(25.hours()).timestamp());
        app.assert_database_has("incidents", json!({ "monitor_id": monitor.id, "cause": cause }))
            .await;
    }

    Ok(())
}

#[laravel::test]
async fn every_way_to_report_a_success_closes_the_incident(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();

    for rest in ["", "/0", "?status=up&msg=OK&ping=", "?status=&msg=&ping="] {
        let monitor = daily(&app, 1).await?;
        app.post(push_url(&monitor, "/fail")).await.assert_ok();

        app.post(push_url(&monitor, rest)).await.assert_ok();

        assert_eq!(
            Monitor::find_or_fail(monitor.id).await?.status,
            MonitorStatus::Up,
            "{rest}"
        );
        assert_eq!(
            Incident::query()
                .filter(Incident::monitor_id.eq(monitor.id) & Incident::resolved_at.is_null())
                .count()
                .await?,
            0
        );
    }

    Ok(())
}

#[laravel::test]
async fn reported_and_missed_runs_count_together_until_one_succeeds(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let _queue = queue::fake();
    let monitor = daily(&app, 3).await?;

    app.post(push_url(&monitor, "/1")).await.assert_ok();
    app.travel(25.hours());
    assert_eq!(look(&app, &monitor).await?.consecutive_failures, 2);

    app.post(push_url(&monitor, "")).await.assert_ok();
    assert_eq!(Monitor::find_or_fail(monitor.id).await?.consecutive_failures, 0);

    for expected in [MonitorStatus::Up, MonitorStatus::Up, MonitorStatus::Down] {
        app.post(push_url(&monitor, "/1")).await.assert_ok();
        assert_eq!(Monitor::find_or_fail(monitor.id).await?.status, expected);
    }

    Ok(())
}

#[laravel::test]
async fn a_signal_nobody_knows_is_not_mistaken_for_a_success(app: Application) -> laravel::Result<()> {
    let monitor = Monitor::factory().push().create().await?;

    for rest in ["/failed", "/256", "/-1", "/start/now"] {
        app.post(push_url(&monitor, rest)).await.assert_not_found();
    }
    app.post("/api/push/unknown/fail").await.assert_not_found();

    app.assert_database_count("check_results", 0).await;

    Ok(())
}

#[laravel::test]
async fn a_run_is_timed_from_its_start(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let admin = User::factory().create().await?;
    let monitor = daily(&app, 1).await?;
    app.travel(24.hours());

    app.get(push_url(&monitor, "/start")).await.assert_ok();

    // Starting says nothing about how it will end.
    app.assert_database_count("check_results", 1).await;
    let running = Monitor::find_or_fail(monitor.id).await?;
    assert_eq!(running.run_started_at, Some(laravel::now().timestamp()));
    assert_eq!(running.next_check_at, laravel::now().plus(2.hours()).timestamp());

    app.travel(20.minutes());
    app.get(push_url(&monitor, "?ping=5")).await.assert_ok();

    assert_eq!(latest(&monitor).await?.run_ms, Some(20 * 60 * 1000));
    assert_eq!(latest(&monitor).await?.response_time_ms, None);
    assert_eq!(Monitor::find_or_fail(monitor.id).await?.run_started_at, None);

    // The page is about how long the job takes; the overview keeps to response times.
    app.get(format!("/monitors/{}", monitor.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("monitor.avg_response_ms", 20 * 60 * 1000)
        .equals("timings.p50_ms", 20 * 60 * 1000);
    app.get("/monitors")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .load_deferred_props()
        .await
        .equals(&format!("history.monitors.{}.avg_response_ms", monitor.id), Value::Null);

    // Without a start, the job's own word for it counts.
    app.get(push_url(&monitor, "?status=up&ping=1234.4")).await.assert_ok();
    assert_eq!(latest(&monitor).await?.run_ms, Some(1234));

    Ok(())
}

#[laravel::test]
async fn a_run_that_does_not_finish_is_a_failure(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-05-04T03:00:00Z".parse::<laravel::time::Timestamp>()?);
    let _queue = queue::fake();
    let monitor = daily(&app, 1).await?;

    app.post(push_url(&monitor, "/start")).await.assert_ok();
    app.travel(119.minutes());
    assert_eq!(look(&app, &monitor).await?.status, MonitorStatus::Up);

    app.travel(1.minutes());
    let monitor = look(&app, &monitor).await?;

    assert_eq!(monitor.status, MonitorStatus::Down);
    assert_eq!(monitor.run_started_at, None);
    assert_eq!(
        latest(&monitor).await?.message.as_deref(),
        Some("Started at 03:00 UTC but did not finish")
    );
    // The next run is a day after this one started.
    assert_eq!(monitor.next_check_at, laravel::now().plus(23.hours()).timestamp());

    Ok(())
}

#[laravel::test]
async fn a_second_start_begins_the_run_again(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let _queue = queue::fake();
    let monitor = daily(&app, 1).await?;

    app.post(push_url(&monitor, "/start")).await.assert_ok();
    app.travel(90.minutes());
    app.post(push_url(&monitor, "/start")).await.assert_ok();
    app.travel(90.minutes());
    assert_eq!(look(&app, &monitor).await?.status, MonitorStatus::Up);
    app.post(push_url(&monitor, "/0")).await.assert_ok();

    assert_eq!(latest(&monitor).await?.run_ms, Some(90 * 60 * 1000));

    Ok(())
}

#[laravel::test]
async fn trouble_of_a_paused_monitor_does_not_count(app: Application) -> laravel::Result<()> {
    let monitor = Monitor::factory().push().paused().create().await?;

    app.post(push_url(&monitor, "/start")).await.assert_ok();
    app.post(push_url(&monitor, "/fail")).await.assert_ok();

    app.assert_database_count("check_results", 0).await;
    assert_eq!(Monitor::find_or_fail(monitor.id).await?.run_started_at, None);

    Ok(())
}

#[laravel::test]
async fn changing_a_monitor_leaves_its_run_going(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let admin = User::factory().create().await?;
    let monitor = daily(&app, 1).await?;
    app.post(push_url(&monitor, "/start")).await.assert_ok();
    let started_at = laravel::now();
    app.travel(1.minutes());
    let mut form = push_form();
    form["max_run_seconds"] = json!(600);

    app.put(format!("/monitors/{}", monitor.id))
        .acting_as(&admin)
        .json(&form)
        .await
        .assert_redirect();

    let monitor = Monitor::find_or_fail(monitor.id).await?;
    assert_eq!(monitor.run_started_at, Some(started_at.timestamp()));
    assert_eq!(monitor.next_check_at, started_at.plus(10.minutes()).timestamp());

    Ok(())
}

#[laravel::test]
async fn the_end_of_what_a_job_printed_is_kept(app: Application) -> laravel::Result<()> {
    let monitor = Monitor::factory().push().create().await?;
    let long = format!("{}\nthe end é", "é".repeat(20_000));
    let ampersands = "&".repeat(5000);

    for (body, content_type) in [
        (long.as_bytes().to_vec(), "application/x-www-form-urlencoded"),
        (ampersands.as_bytes().to_vec(), "application/x-www-form-urlencoded"),
        (b"{ not json".to_vec(), "application/json"),
        (b"a\0b\xff".to_vec(), "text/plain"),
        (
            [vec![b'x'; 3 * 1024 * 1024], b"the end".to_vec()].concat(),
            "application/x-www-form-urlencoded",
        ),
        (b"".to_vec(), "multipart/form-data"),
    ] {
        app.post(push_url(&monitor, "/1"))
            .header("content-type", content_type)
            .body(body)
            .await
            .assert_ok();
    }

    let outputs: Vec<Option<String>> = monitor
        .check_results()
        .order_by(CheckResult::id.asc())
        .get()
        .await?
        .into_iter()
        .map(|result| result.response)
        .collect();
    let first = outputs[0].as_deref().unwrap();
    assert!(first.ends_with("é\nthe end é") && first.starts_with('é'));
    assert!((10_000..=10_240).contains(&first.len()));
    assert_eq!(outputs[1].as_deref(), Some(ampersands.as_str()));
    assert_eq!(outputs[2].as_deref(), Some("{ not json"));
    assert_eq!(outputs[3].as_deref(), Some("ab\u{fffd}"));
    let last = outputs[4].as_deref().unwrap();
    assert!(last.len() == 10_240 && last.ends_with("the end"));
    assert_eq!(outputs[5], None);

    Ok(())
}

#[laravel::test]
async fn output_is_for_admins_only(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let http = laravel::http::client::fake();
    NotificationChannel::factory().create().await?;
    let monitor = daily(&app, 1).await?;
    let page = create!(StatusPage::factory() { slug: "acme" }).await?;
    page.monitors().attach([&monitor]).await?;

    app.post(push_url(&monitor, "/1"))
        .body("password=hunter2")
        .await
        .assert_ok();
    let incident = Incident::query().first_or_fail().await?;
    let result = latest(&monitor).await?;

    let bucket = result.checked_at.as_second().div_euclid(900) * 900;
    for url in [
        format!("/monitors/{}?at={bucket}", monitor.id),
        format!("/incidents/{}", incident.id),
    ] {
        app.get(&url).acting_as(&admin).await.assert_ok().assert_see("hunter2");
        app.get(&url)
            .acting_as(&viewer)
            .await
            .assert_ok()
            .assert_dont_see("hunter2");
    }
    app.get("/status/acme").await.assert_ok().assert_dont_see("hunter2");

    // Also after the monitor became something else.
    let mut form = push_form();
    form["kind"] = json!("ping");
    form["host"] = json!("10.0.0.1");
    app.put(format!("/monitors/{}", monitor.id))
        .acting_as(&admin)
        .json(&form)
        .await
        .assert_redirect();
    app.get(format!("/monitors/{}", monitor.id))
        .acting_as(&viewer)
        .await
        .assert_dont_see("hunter2");

    for (access, sees) in [(ApiAccess::Write, true), (ApiAccess::Read, false)] {
        let token = ApiKey::generate_token();
        create!(ApiKey {
            user: &admin,
            name: "CI",
            token_hash: ApiKey::hash(&token),
            token_prefix: ApiKey::prefix(&token),
            access,
        })
        .await?;
        for query in ["", "?limit=5"] {
            let response = app
                .get(format!("/api/v1/monitors/{}/results{query}", monitor.id))
                .token(&token)
                .await;
            response.assert_ok();
            assert_eq!(String::from_utf8_lossy(response.bytes()).contains("hunter2"), sees);
        }
    }

    // The alert went out, and neither it nor the log says what the job printed.
    assert!(!http.sent().is_empty());
    assert!(
        http.sent()
            .iter()
            .all(|sent| !String::from_utf8_lossy(sent.body()).contains("hunter2"))
    );
    let log = serde_json::to_string(&LogEntry::query().get().await?)?;
    assert!(log.contains("Reported a failure (exit code 1)"));
    assert!(!log.contains("hunter2"));

    Ok(())
}
