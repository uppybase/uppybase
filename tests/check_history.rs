use app::actions::probes::Outcome;
use app::actions::{monitors, retention, rollups, uptime};
use app::models::{CheckResult, Incident, Monitor, StatusPage};
use laravel::db;
use laravel::model::{create, row};
use laravel::testing::prelude::*;
use laravel::time::civil::{self, Date};

#[derive(Debug, PartialEq, db::FromRow)]
struct Rollup {
    day: Date,
    checks: i64,
    failures: i64,
    response_count: i64,
    response_sum_ms: i64,
    min_response_ms: Option<i32>,
    max_response_ms: Option<i32>,
}

impl Rollup {
    fn of(day: Date, checks: i64, failures: i64, times: &[i32]) -> Self {
        Self {
            day,
            checks,
            failures,
            response_count: times.len() as i64,
            response_sum_ms: times.iter().map(|&ms| i64::from(ms)).sum(),
            min_response_ms: times.iter().copied().min(),
            max_response_ms: times.iter().copied().max(),
        }
    }
}

async fn rollups_of(monitor: &Monitor) -> laravel::Result<Vec<Rollup>> {
    let id = monitor.id;

    db::query!(
        "SELECT day, checks, failures, response_count, response_sum_ms, min_response_ms, max_response_ms
         FROM check_rollups WHERE monitor_id = {id} ORDER BY day"
    )
    .select_as::<Rollup>()
    .await
}

/// A monitor that tolerates failures, so recording one opens no incident.
async fn tolerant_monitor() -> laravel::Result<Monitor> {
    create!(Monitor::factory() { retries: 100 }).await
}

async fn record(monitor: &Monitor, outcome: Outcome) -> laravel::Result<()> {
    monitors::record(Monitor::find_or_fail(monitor.id).await?, outcome).await?;

    Ok(())
}

#[laravel::test]
async fn recorded_checks_roll_up_into_their_utc_day(app: Application) -> laravel::Result<()> {
    let monitor = tolerant_monitor().await?;
    let first = civil::date(2026, 11, 20);

    app.travel_to(first.at(23, 59, 40, 0).in_tz("UTC")?);
    record(&monitor, Outcome::up(Some(100), None)).await?;
    record(&monitor, Outcome::down("Connection refused")).await?;
    record(&monitor, Outcome::up(Some(41), None)).await?;
    app.travel(30.seconds());
    record(&monitor, Outcome::up(Some(300), None)).await?;

    let second = first.tomorrow()?;
    let expected = vec![Rollup::of(first, 3, 1, &[100, 41]), Rollup::of(second, 1, 0, &[300])];
    assert_eq!(rollups_of(&monitor).await?, expected);

    // Rolling the same days up again from the raw results agrees with the per-check increments.
    rollups::rebuild(first).await?;
    assert_eq!(rollups_of(&monitor).await?, expected);

    Ok(())
}

#[laravel::test]
async fn concurrent_checks_of_a_monitor_all_land_in_its_rollup(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let monitor = tolerant_monitor().await?;
    let today = laravel::time::today();

    let outcomes = [
        Outcome::up(Some(120), None),
        Outcome::up(Some(80), None),
        Outcome::down("Timed out"),
        Outcome::up(None, None),
    ];

    let (a, b, c, d) = tokio::join!(
        rollups::add(monitor.id, today, &outcomes[0]),
        rollups::add(monitor.id, today, &outcomes[1]),
        rollups::add(monitor.id, today, &outcomes[2]),
        rollups::add(monitor.id, today, &outcomes[3]),
    );
    a?;
    b?;
    c?;
    d?;

    assert_eq!(rollups_of(&monitor).await?, vec![Rollup::of(today, 4, 1, &[120, 80])]);

    Ok(())
}

#[laravel::test]
async fn daily_history_matches_the_raw_history_it_replaces(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let monitor = tolerant_monitor().await?;
    let quiet = tolerant_monitor().await?;
    let now = laravel::now();

    // Averages such as 100.5 and 333.33 check that both paths round the same way.
    let rows = [
        (0, true, Some(100)),
        (1, true, Some(101)),
        (2, false, None),
        (26, true, Some(100)),
        (27, true, Some(200)),
        (28, true, Some(700)),
        (30, false, None),
        (24 * 9 + 5, true, Some(1)),
        (24 * 9 + 6, true, Some(2)),
        (24 * 80, false, None),
    ];
    for (hours_ago, up, response_time_ms) in rows {
        create!(CheckResult::factory() {
            monitor: &monitor,
            up,
            response_time_ms,
            checked_at: now.minus(hours_ago.hours()),
        })
        .await?;
    }

    rollups::rebuild(now.minus(89.days()).date()).await?;

    let ids = [monitor.id, quiet.id];
    let raw = uptime::history(&ids, 24 * 60 * 60, 90).await?;
    let daily = uptime::daily_history(&ids, 90).await?;

    for id in ids {
        assert_eq!(serde_json::to_value(&daily[&id])?, serde_json::to_value(&raw[&id])?);
    }

    Ok(())
}

#[laravel::test]
async fn todays_bar_counts_raw_results_that_have_no_rollup_yet(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let monitor = tolerant_monitor().await?;

    create!(CheckResult::factory() { monitor: &monitor, response_time_ms: 90 }).await?;
    record(&monitor, Outcome::down("Timed out")).await?;

    let history = uptime::daily_history(&[monitor.id], 90).await?;
    let today = &history[&monitor.id][89];
    assert_eq!((today.checks, today.failures), (2, 1));
    assert_eq!(today.avg_response_ms, Some(90));

    Ok(())
}

#[laravel::test]
async fn a_status_page_keeps_its_history_after_raw_results_are_pruned(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let present = laravel::now();
    let page = create!(StatusPage::factory() { slug: "acme" }).await?;
    let monitor = tolerant_monitor().await?;
    page.monitors().attach(&monitor).await?;

    app.travel_to(present.minus(40.days()));
    record(&monitor, Outcome::up(Some(100), None)).await?;
    record(&monitor, Outcome::down("Timed out")).await?;
    app.travel_to(present.clone());
    record(&monitor, Outcome::up(Some(200), None)).await?;

    retention::prune().await?;

    app.assert_database_count("check_results", 1).await;
    app.get("/status/acme")
        .await
        .assert_inertia()
        .equals(
            "status.history_starts_at",
            present.minus(89.days()).date().in_tz("UTC")?.timestamp().as_second(),
        )
        .has_count("status.monitors.0.days", 90)
        .equals("status.monitors.0.days.49", json!([2, 1, 100]))
        .equals("status.monitors.0.days.89", json!([1, 0, 200]))
        .equals("status.monitors.0.uptime", 1.0);

    Ok(())
}

#[laravel::test]
async fn pruning_keeps_whole_days_inside_the_retention_windows(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let monitor = tolerant_monitor().await?;
    let cutoff = laravel::time::today()
        .checked_sub(31.days())?
        .at(0, 0, 0, 0)
        .in_tz("UTC")?;

    // More than one chunk of expired results, so the delete has to loop.
    let expired = (1..=5_100).map(|seconds| {
        row!(CheckResult {
            monitor_id: monitor.id,
            up: true,
            response_time_ms: 100,
            checked_at: cutoff.minus(seconds.seconds()),
        })
    });
    CheckResult::insert(expired).await?;
    create!(CheckResult::factory() { monitor: &monitor, checked_at: cutoff.clone() }).await?;
    create!(CheckResult::factory() { monitor: &monitor }).await?;

    let today = laravel::time::today();
    for days_ago in [401, 400] {
        rollups::add(
            monitor.id,
            today.checked_sub(days_ago.days())?,
            &Outcome::up(None, None),
        )
        .await?;
    }

    retention::prune().await?;

    app.assert_database_count("check_results", 2).await;
    let oldest = CheckResult::query()
        .order_by(CheckResult::checked_at.asc())
        .first_or_fail()
        .await?;
    assert_eq!(oldest.checked_at, cutoff.timestamp());
    let days: Vec<Date> = rollups_of(&monitor)
        .await?
        .into_iter()
        .map(|rollup| rollup.day)
        .collect();
    assert_eq!(days, vec![today.checked_sub(400.days())?]);

    Ok(())
}

fn short_retention() -> Application {
    app::testing::configure()
        .with_env("CHECK_RESULTS_RETENTION_DAYS", "7")
        .with_env("CHECK_ROLLUPS_RETENTION_DAYS", "10")
        .create()
}

#[laravel::test(app = short_retention)]
async fn the_retention_windows_are_configurable(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let monitor = tolerant_monitor().await?;
    let now = laravel::now();

    create!(CheckResult::factory() { monitor: &monitor, checked_at: now.minus(8.days()) }).await?;
    create!(CheckResult::factory() { monitor: &monitor, checked_at: now.minus(6.days()) }).await?;
    rollups::add(monitor.id, now.minus(11.days()).date(), &Outcome::up(None, None)).await?;

    retention::prune().await?;

    app.assert_database_count("check_results", 1).await;
    app.assert_database_count("check_rollups", 0).await;

    Ok(())
}

#[laravel::test]
async fn the_rebuild_command_rolls_up_raw_results_inside_the_window(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let monitor = tolerant_monitor().await?;
    let now = laravel::now();
    let three_days_ago = now.minus(3.days());

    create!(CheckResult::factory() { monitor: &monitor, response_time_ms: 80, checked_at: three_days_ago.clone() })
        .await?;
    create!(CheckResult::factory() {
        monitor: &monitor,
        up: false,
        response_time_ms: None::<i32>,
        checked_at: three_days_ago.clone(),
    })
    .await?;
    // Outside the raw retention window, where pruning may already have removed part of the day.
    create!(CheckResult::factory() { monitor: &monitor, checked_at: now.minus(40.days()) }).await?;
    // A drifted rollup is replaced, not added to.
    rollups::add(monitor.id, three_days_ago.date(), &Outcome::up(Some(5), None)).await?;

    for _ in 0..2 {
        app.command("rollups:rebuild")
            .await
            .assert_successful()
            .assert_error_output_contains("Rebuilt 1 daily rollups");

        assert_eq!(
            rollups_of(&monitor).await?,
            vec![Rollup::of(three_days_ago.date(), 2, 1, &[80])]
        );
    }

    Ok(())
}

#[laravel::test]
async fn downtime_counts_the_part_of_each_incident_since_the_start(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let now = laravel::now();
    let monitor = Monitor::factory().create().await?;
    let quiet = Monitor::factory().create().await?;

    create!(Incident {
        monitor: &monitor,
        started_at: now.minus(3.days()),
        resolved_at: now.minus(2.days()),
    })
    .await?;
    create!(Incident {
        monitor: &monitor,
        started_at: now.minus(25.hours()),
        resolved_at: now.minus(24.hours()).plus(30.minutes()),
    })
    .await?;
    create!(Incident {
        monitor: &monitor,
        started_at: now.minus(10.minutes()),
    })
    .await?;

    let since = now.minus(24.hours()).timestamp().as_second();
    let downtime = uptime::downtime(&[monitor.id, quiet.id], since).await?;

    assert_eq!(downtime.get(&monitor.id), Some(&(40 * 60)));
    assert_eq!(downtime.get(&quiet.id), None);

    Ok(())
}
