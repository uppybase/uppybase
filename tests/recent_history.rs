use app::actions::{recent_history, uptime};
use app::models::{CheckResult, Monitor, MonitorStatus, User};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::{ZonedDateTime, civil};

const HALF_HOUR: i64 = 30 * 60;

fn noon() -> laravel::Result<ZonedDateTime> {
    Ok(civil::date(2026, 11, 20).at(12, 10, 0, 0).in_tz("UTC")?)
}

async fn check(monitor: &Monitor, up: bool, checked_at: ZonedDateTime) -> laravel::Result<()> {
    create!(CheckResult::factory() { monitor, up, checked_at }).await?;

    Ok(())
}

/// The checks in the last half-hours of a monitor, the one in progress last.
async fn latest_checks(monitor: &Monitor, count: usize) -> laravel::Result<Vec<i64>> {
    let history = recent_history::all().await?;
    let buckets = &history[&monitor.id];

    Ok(buckets[buckets.len() - count..]
        .iter()
        .map(|bucket| bucket.checks)
        .collect())
}

#[laravel::test]
async fn everyone_shares_one_reading_for_half_a_minute(app: Application) -> laravel::Result<()> {
    app.travel_to(noon()?);
    let monitor = Monitor::factory().create().await?;
    check(&monitor, true, laravel::now()).await?;
    assert_eq!(latest_checks(&monitor, 1).await?, [1]);

    check(&monitor, true, laravel::now()).await?;
    app.travel(29.seconds());
    assert_eq!(latest_checks(&monitor, 1).await?, [1]);

    app.travel(1.second());
    assert_eq!(latest_checks(&monitor, 1).await?, [2]);

    Ok(())
}

#[laravel::test]
async fn finished_half_hours_are_not_read_again(app: Application) -> laravel::Result<()> {
    app.travel_to(noon()?);
    let monitor = Monitor::factory().create().await?;
    check(&monitor, true, laravel::now().minus(1.hour())).await?;
    assert_eq!(latest_checks(&monitor, 3).await?, [1, 0, 0]);

    // Nothing the app does adds a check to a finished half-hour, so one that is there now shows whether it was read.
    check(&monitor, true, laravel::now().minus(1.hour())).await?;
    app.travel(1.minute());
    assert_eq!(latest_checks(&monitor, 3).await?, [1, 0, 0]);

    // A move can replace the database, so once in a while the whole day is read again after all.
    app.travel(6.hours());
    let history = recent_history::all().await?;
    assert_eq!(history[&monitor.id].iter().map(|bucket| bucket.checks).sum::<i64>(), 2);

    Ok(())
}

#[laravel::test]
async fn a_reading_kept_up_to_date_equals_one_read_at_once(app: Application) -> laravel::Result<()> {
    app.travel_to(noon()?);
    let monitor = Monitor::factory().create().await?;
    check(&monitor, false, laravel::now().minus(23.hours())).await?;

    for minutes in [1, 7, 11, 1, 30, 45, 100, 3] {
        recent_history::all().await?;
        // Written after the half-hour it ran in was last read.
        check(&monitor, true, laravel::now()).await?;
        app.travel(minutes.minutes());
        check(&monitor, minutes % 2 == 0, laravel::now()).await?;
    }
    let newcomer = Monitor::factory().create().await?;
    check(&newcomer, true, laravel::now()).await?;
    app.travel(1.minute());

    let kept = recent_history::all().await?;
    let fresh = uptime::history(&[monitor.id, newcomer.id], HALF_HOUR, 48).await?;
    for id in [monitor.id, newcomer.id] {
        assert_eq!(serde_json::to_value(&kept[&id])?, serde_json::to_value(&fresh[&id])?);
    }

    Ok(())
}

#[laravel::test]
async fn a_status_change_shows_on_the_next_poll_of_the_overview(app: Application) -> laravel::Result<()> {
    app.travel_to(noon()?);
    let viewer = User::factory().viewer().create().await?;
    let mut monitor = create!(Monitor::factory() { status: MonitorStatus::Up }).await?;
    let status = format!("statuses.{}", monitor.id);

    let page = app.get("/monitors").acting_as(&viewer).await.assert_inertia();
    page.equals(&status, json!(["up", null]));

    update!(monitor {
        status: MonitorStatus::Down,
        last_checked_at: laravel::now()
    })
    .await?;

    page.reload_only(&["statuses", "sections"])
        .await
        .equals(&status, json!(["down", laravel::now().timestamp().as_second()]))
        .equals("sections.0.status", "down")
        .missing("monitors")
        .missing("history");

    Ok(())
}
