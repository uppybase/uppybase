use app::actions::alert_worker;
use app::automations::events::{self, EventType};
use app::jobs::{MatchFlows, SendAlert};
use app::models::{Incident, Monitor, MonitorStatus, NotificationChannel, User};
use app::workflows::RunFlow;
use laravel::foundation::Host;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::workflow::Workflow;
use laravel::{process, queue};

fn worker(queues: &[&str]) -> Host {
    Host::Worker {
        connection: "redis".into(),
        queues: queues.iter().map(|queue| (*queue).to_owned()).collect(),
    }
}

#[laravel::test]
async fn every_worker_for_checks_has_one_for_alerts_beside_it(_app: Application) {
    // What the compose.yaml of earlier versions runs, and what someone without Docker may.
    assert!(alert_worker::is_needed_by(&worker(&["default", "subscribers"])));
    assert!(alert_worker::is_needed_by(&worker(&["default"])));
    // Here checks could still take up every place.
    assert!(alert_worker::is_needed_by(&worker(&["alerts", "default"])));

    assert!(!alert_worker::is_needed_by(&worker(&["alerts"])));
    assert!(!alert_worker::is_needed_by(&Host::Server));
}

#[laravel::test]
async fn the_worker_for_alerts_works_only_their_queue(app: Application) -> laravel::Result<()> {
    let processes = process::fake();

    app.tick("alert-worker").await?;

    processes.assert_ran_where(|process| {
        process.arguments() == ["queue:work", "--queue=alerts", "--concurrency=4"] && process.timeout().is_none()
    });

    Ok(())
}

#[laravel::test]
async fn nothing_between_an_outage_and_its_alert_waits_behind_checks(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    User::factory().create().await?;
    NotificationChannel::factory().create().await?;
    let monitor = create!(Monitor::factory() { status: MonitorStatus::Down }).await?;
    let incident = create!(Incident {
        monitor: &monitor,
        cause: "Unexpected status 503",
        started_at: laravel::now(),
    })
    .await?;

    let event = events::record(EventType::MonitorDown, &monitor, Some(&incident)).await?;
    queue.assert_pushed_where::<MatchFlows>(|job| job.queue() == "alerts");
    drop(queue);

    let queue = queue::fake().only::<SendAlert>();
    app.job(MatchFlows { event_id: event.id }).await.assert_succeeded();
    queue.assert_pushed_where::<SendAlert>(|job| job.queue() == "alerts");
    assert_eq!(RunFlow::queue(), Some("alerts"));

    Ok(())
}

#[laravel::test]
async fn a_worker_waits_for_the_alert_that_is_on_its_way_when_it_stops(app: Application) {
    let time_to_stop = app.config().server.shutdown_timeout;

    assert!(time_to_stop > alert_worker::STOP_SECONDS.seconds());
}
