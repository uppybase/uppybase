use app::actions::{engine, monitors};
use app::jobs::CheckMonitor;
use app::models::Monitor;
use laravel::model::create;
use laravel::queue;
use laravel::testing::prelude::*;

#[laravel::test]
async fn due_monitors_are_queued_for_a_check(_app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    let due = Monitor::factory().create().await?;
    let later = create!(Monitor::factory() { next_check_at: laravel::now().plus(5.minutes()) }).await?;

    monitors::dispatch_due().await?;

    queue.assert_pushed_times::<CheckMonitor>(1);
    queue.assert_pushed_where::<CheckMonitor>(|job| job.monitor_id == due.id);
    queue.assert_not_pushed_where::<CheckMonitor>(|job| job.monitor_id == later.id);

    Ok(())
}

#[laravel::test]
async fn paused_monitors_are_skipped(_app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    Monitor::factory().paused().create().await?;

    monitors::dispatch_due().await?;

    queue.assert_nothing_pushed();

    Ok(())
}

#[laravel::test]
async fn a_dispatched_monitor_waits_for_its_next_interval(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    create!(Monitor::factory() { interval_seconds: 60 }).await?;

    monitors::dispatch_due().await?;
    monitors::dispatch_due().await?;
    queue.assert_pushed_times::<CheckMonitor>(1);

    drop(queue);
    let queue = queue::fake();
    app.travel(61.seconds());
    monitors::dispatch_due().await?;
    queue.assert_pushed_times::<CheckMonitor>(1);

    Ok(())
}

#[laravel::test]
async fn a_monitor_whose_check_still_waits_is_not_queued_again(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    let web = create!(Monitor::factory() { interval_seconds: 60 }).await?;
    let push = Monitor::factory().push().create().await?;

    for _ in 0..10 {
        monitors::dispatch_due().await?;
        app.travel(61.seconds());
    }
    queue.assert_pushed_times::<CheckMonitor>(2);
    // It stays due, so its next check is queued as soon as the last one is out of the way.
    assert!(Monitor::find_or_fail(web.id).await?.next_check_at <= laravel::now().timestamp());

    // Nothing took these off the queue, as when it was cleared.
    app.travel(6.minutes());
    monitors::dispatch_due().await?;
    for monitor in [web, push] {
        let count = queue
            .pushed::<CheckMonitor>()
            .iter()
            .filter(|job| job.monitor_id == monitor.id)
            .count();
        assert_eq!(count, 2, "{}", monitor.name);
    }

    Ok(())
}

#[laravel::test]
async fn monitors_that_became_due_together_are_spread_out_after_their_first_check(
    app: Application,
) -> laravel::Result<()> {
    let queue = queue::fake();
    app.freeze_second();
    let start = laravel::now().timestamp();
    for _ in 0..120 {
        create!(Monitor::factory() { interval_seconds: 60, next_check_at: start }).await?;
    }
    // On its own among them, so it keeps its rhythm.
    let hourly = create!(Monitor::factory() { interval_seconds: 3600, next_check_at: start }).await?;

    monitors::dispatch_due().await?;
    queue.assert_pushed_times::<CheckMonitor>(121);

    let next = Monitor::query()
        .filter(Monitor::interval_seconds.eq(60))
        .pluck(Monitor::next_check_at)
        .await?;
    let ticks: std::collections::HashSet<i64> =
        next.iter().map(|at| (at.as_second() - start.as_second()) / 5).collect();
    assert!(ticks.len() >= 5, "{ticks:?}");
    assert!(
        next.iter()
            .all(|at| *at >= start.plus(30.seconds()) && *at <= start.plus(60.seconds())),
        "never later than their interval, and not right away again"
    );
    assert_eq!(
        Monitor::find_or_fail(hourly.id).await?.next_check_at,
        start.plus(3600.seconds())
    );

    Ok(())
}

#[laravel::test]
async fn a_check_that_changes_the_next_deadline_itself_keeps_it(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let _http = laravel::http::client::fake().with("*", 503);
    let monitor = create!(Monitor::factory() {
        interval_seconds: 600,
        retries: 2,
        retry_interval_seconds: Some(20),
    })
    .await?;

    // The queue runs the job on the spot here, so it is done before the scheduler looks at the next deadline.
    monitors::dispatch_due().await?;

    assert_eq!(
        Monitor::find_or_fail(monitor.id).await?.next_check_at,
        laravel::now().plus(20.seconds()).timestamp()
    );

    Ok(())
}

#[laravel::test]
async fn a_monitor_keeps_its_rhythm_when_the_scheduler_is_late(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let queue = queue::fake();
    let monitor = create!(Monitor::factory() { interval_seconds: 60 }).await?;
    let due = monitor.next_check_at;

    app.travel(4.seconds());
    monitors::dispatch_due().await?;
    assert_eq!(
        Monitor::find_or_fail(monitor.id).await?.next_check_at,
        due.plus(60.seconds())
    );

    // After a long outage the monitor is checked once and starts a fresh rhythm, without a backlog.
    drop(queue);
    let _queue = queue::fake();
    app.travel(10.minutes());
    monitors::dispatch_due().await?;
    assert_eq!(
        Monitor::find_or_fail(monitor.id).await?.next_check_at.as_second(),
        laravel::now().plus(60.seconds()).timestamp().as_second()
    );

    Ok(())
}

#[laravel::test]
async fn the_overview_reports_whether_the_engine_is_alive(app: Application) -> laravel::Result<()> {
    let user = app::models::User::factory().create().await?;

    app.get("/")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("engine.scheduler", false)
        .equals("engine.worker", false);

    monitors::dispatch_due().await?;
    app.tick("worker-heartbeat").await?;

    // Without its other half no alert would go out, so that counts as a worker that stopped.
    app.get("/")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("engine.worker", false);

    app.tick("alert-worker-heartbeat").await?;

    app.get("/")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("engine.scheduler", true)
        .equals("engine.worker", true);

    app.travel(2.minutes());

    app.get("/")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("engine.scheduler", false);

    Ok(())
}

#[laravel::test]
async fn a_cache_that_the_scheduler_and_the_worker_cannot_share_is_noticed(app: Application) {
    let with = |store: &str, queue: &str| {
        let mut config = app.config().clone();
        config.cache.default = store.into();
        config.queue.default = queue.into();

        engine::has_split_cache(&config)
    };

    assert!(with("memory", "redis"));
    assert!(with("memory", "database"));
    assert!(!with("redis", "redis"));
    assert!(!with("database", "database"));
    // Everything happens in one process here.
    assert!(!with("memory", "sync"));
}
