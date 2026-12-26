use app::actions::probes::Outcome;
use app::actions::uptime::Outage;
use app::actions::{maintenance, monitors, service_incidents, services, uptime};
use app::automations::events::Payload;
use app::models::{
    AffectedService, FlowRun, Impact, Incident, LogEntry, MaintenanceWindow, Monitor, MonitorStatus, RecordedEvent,
    Requirement, Service, ServiceDependency, ServiceRole, ServiceRoleMember, ServiceStatus, User,
};
use laravel::model::{create, update};
use laravel::queue;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

/// A monitor that goes down on its first failure, so a test needs one check per change.
async fn monitor(name: &str) -> laravel::Result<Monitor> {
    create!(Monitor::factory() { name, status: MonitorStatus::Up, retries: 0 }).await
}

/// A service with one critical role that these monitors play, recorded as it stands.
async fn service(name: &str, requirement: Requirement, monitors: &[&Monitor]) -> laravel::Result<Service> {
    let service = create!(Service::factory() { name }).await?;
    let role = create!(ServiceRole::factory() { service_id: service.id, name: "Web", requirement }).await?;

    for monitor in monitors {
        create!(ServiceRoleMember {
            service_role_id: role.id,
            monitor_id: monitor.id
        })
        .await?;
    }

    service_incidents::sync().await?;

    Ok(service)
}

async fn needs(service: &Service, other: &Service, impact: Impact) -> laravel::Result<()> {
    create!(ServiceDependency {
        service_id: service.id,
        depends_on_service_id: other.id,
        impact,
    })
    .await?;

    Ok(())
}

async fn fail(monitor: &Monitor) -> laravel::Result<()> {
    let monitor = Monitor::find_or_fail(monitor.id).await?;
    monitors::record(monitor, Outcome::down("Timed out")).await?;

    Ok(())
}

async fn pass(monitor: &Monitor) -> laravel::Result<()> {
    let monitor = Monitor::find_or_fail(monitor.id).await?;
    monitors::record(monitor, Outcome::up(None, None)).await?;

    Ok(())
}

async fn incidents_of(service: &Service) -> laravel::Result<Vec<Incident>> {
    Incident::query()
        .filter(Incident::service_id.eq(service.id))
        .order_by(Incident::started_at.asc())
        .get()
        .await
}

async fn events_of(service: &Service) -> laravel::Result<Vec<String>> {
    RecordedEvent::query()
        .filter(RecordedEvent::subject_id.eq(service.id))
        .order_by(RecordedEvent::occurred_at.asc())
        .order_by(RecordedEvent::id.asc())
        .pluck(RecordedEvent::kind)
        .await
}

async fn uptime_of(service: &Service) -> laravel::Result<f64> {
    Ok(uptime::of_services(&[service], 30).await?[&service.id])
}

#[laravel::test]
async fn a_service_gets_one_incident_when_its_last_monitor_fails_and_loses_it_on_recovery(
    app: Application,
) -> laravel::Result<()> {
    let _queue = queue::fake();
    app.freeze_time();
    let (one, two) = (monitor("Web 1").await?, monitor("Web 2").await?);
    let shop = service("Shop", Requirement::Redundant, &[&one, &two]).await?;
    assert!(events_of(&shop).await?.is_empty(), "a healthy new service has no news");

    fail(&one).await?;
    assert!(
        incidents_of(&shop).await?.is_empty(),
        "one of two is a risk, not an outage"
    );

    app.travel(1.minute());
    fail(&two).await?;

    let incidents = incidents_of(&shop).await?;
    assert_eq!(incidents.len(), 1);
    assert_eq!(incidents[0].cause.as_deref(), Some("Web down"));
    assert!(incidents[0].resolved_at.is_none());
    let parts = Incident::query()
        .filter(Incident::parent_incident_id.eq(incidents[0].id))
        .count()
        .await?;
    assert_eq!(parts, 2, "both monitors are part of it, also the one that failed first");

    app.travel(10.minutes());
    pass(&one).await?;

    let incidents = incidents_of(&shop).await?;
    assert_eq!(incidents.len(), 1);
    let resolved_at = incidents[0].resolved_at.expect("a resolved incident");
    // To the second, as the database keeps less of a moment than the clock gives.
    assert_eq!(resolved_at.as_second(), laravel::now().timestamp().as_second());
    let events = events_of(&shop).await?;
    assert_eq!(events[..2], ["service.at_risk", "service.down"]);
    // Both happened in the same, frozen moment.
    assert_eq!(events.len(), 4);
    assert!(events[2..].contains(&"service.up".to_owned()) && events[2..].contains(&"service.at_risk".to_owned()));
    assert_eq!(
        FlowRun::query()
            .filter(FlowRun::incident_id.eq(incidents[0].id))
            .count()
            .await?,
        0
    );

    let logged = LogEntry::query()
        .filter(LogEntry::subject_id.eq(shop.id))
        .order_by(LogEntry::created_at.asc())
        .pluck(LogEntry::event)
        .await?;
    assert_eq!(logged, ["service.down", "service.recovered"]);

    Ok(())
}

#[laravel::test]
async fn an_event_keeps_how_every_role_stood(_app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    let web = monitor("Web").await?;
    let shop = service("Shop", Requirement::All, &[&web]).await?;

    fail(&web).await?;

    let event = RecordedEvent::query()
        .filter(RecordedEvent::subject_id.eq(shop.id))
        .first_or_fail()
        .await?;
    assert_eq!(event.subject_type, "service");
    assert!(event.monitor_id.is_none());
    let snapshot = Payload::of(&event).service.expect("a service in the payload");
    assert_eq!(snapshot.name, "Shop");
    assert_eq!(snapshot.status, ServiceStatus::Down);
    assert_eq!(snapshot.roles[0].name, "Web");
    assert_eq!(snapshot.roles[0].status, ServiceStatus::Down);

    Ok(())
}

#[laravel::test]
async fn an_outage_that_returns_within_five_minutes_continues_its_incident(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    app.freeze_time();
    let web = monitor("Web").await?;
    let shop = service("Shop", Requirement::All, &[&web]).await?;

    fail(&web).await?;
    app.travel(1.minute());
    pass(&web).await?;
    app.travel(4.minutes());
    fail(&web).await?;

    let incidents = incidents_of(&shop).await?;
    assert_eq!(incidents.len(), 1);
    assert!(incidents[0].resolved_at.is_none());

    pass(&web).await?;
    app.travel(6.minutes());
    fail(&web).await?;

    assert_eq!(incidents_of(&shop).await?.len(), 2);

    Ok(())
}

#[laravel::test]
async fn an_outage_is_one_incident_at_the_cause_with_the_services_it_drags_along(
    app: Application,
) -> laravel::Result<()> {
    let _queue = queue::fake();
    app.freeze_time();
    let viewer = User::factory().viewer().create().await?;
    let disk = monitor("Disk").await?;
    let storage = service("Storage", Requirement::All, &[&disk]).await?;
    let database = service("Database", Requirement::All, &[&monitor("Node").await?]).await?;
    let webshop = service("Webshop", Requirement::All, &[&monitor("Web").await?]).await?;
    let blog = service("Blog", Requirement::All, &[&monitor("Blog web").await?]).await?;
    needs(&database, &storage, Impact::Critical).await?;
    needs(&webshop, &database, Impact::Critical).await?;
    needs(&blog, &database, Impact::Supporting).await?;
    app.travel(1.day());

    fail(&disk).await?;
    app.travel(6.hours());

    assert_eq!(
        Incident::query()
            .filter(Incident::service_id.is_not_null())
            .count()
            .await?,
        1
    );
    let incident = incidents_of(&storage).await?.remove(0);

    app.get(format!("/incidents/{}", incident.id))
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("incident.service.name", "Storage")
        .equals("incident.monitor", json!(null))
        .has_count("affected", 3)
        .equals("timeline.0.kind", "monitor")
        .equals("timeline.0.name", "Disk")
        .equals("timeline.1.kind", "down")
        .equals("timeline.2.kind", "affected")
        .has_count("timeline", 5);
    app.get(format!("/services/{}", webshop.id))
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("incidents", 1)
        .equals("incidents.0.service", "Storage")
        .equals("service.uptime", 0.8);

    pass(&disk).await?;

    let statuses = |service: &Service| {
        AffectedService::query()
            .filter(AffectedService::service_id.eq(service.id) & AffectedService::ended_at.is_not_null())
            .pluck(AffectedService::status)
    };
    assert_eq!(statuses(&webshop).await?, [ServiceStatus::Down]);
    assert_eq!(statuses(&blog).await?, [ServiceStatus::Degraded]);
    assert_eq!(uptime_of(&storage).await?, 0.8);
    assert_eq!(uptime_of(&webshop).await?, 0.8);
    assert_eq!(uptime_of(&blog).await?, 1.0, "being degraded costs no uptime");

    ServiceDependency::query().delete().await?;
    storage.delete().await?;
    service_incidents::sync().await?;
    assert_eq!(
        uptime_of(&webshop).await?,
        0.8,
        "the past does not change with the setup"
    );

    Ok(())
}

#[laravel::test]
async fn a_service_with_trouble_of_its_own_gets_its_own_incident_next_to_the_other(
    app: Application,
) -> laravel::Result<()> {
    let _queue = queue::fake();
    app.freeze_time();
    let (node, web) = (monitor("Node").await?, monitor("Web").await?);
    let database = service("Database", Requirement::All, &[&node]).await?;
    let webshop = service("Webshop", Requirement::All, &[&web]).await?;
    needs(&webshop, &database, Impact::Critical).await?;
    app.travel(1.day());

    fail(&node).await?;
    app.travel(2.hours());
    fail(&web).await?;
    app.travel(2.hours());
    pass(&node).await?;
    app.travel(2.hours());

    assert_eq!(incidents_of(&database).await?.len(), 1);
    let own = incidents_of(&webshop).await?;
    assert_eq!(own.len(), 1);
    assert!(own[0].resolved_at.is_none());
    assert_eq!(
        uptime_of(&webshop).await?,
        0.8,
        "two hours were covered by both and count once"
    );

    Ok(())
}

#[laravel::test]
async fn an_incident_stays_open_while_its_monitor_is_paused_or_under_maintenance(
    app: Application,
) -> laravel::Result<()> {
    let _queue = queue::fake();
    app.freeze_time();
    let web = monitor("Web").await?;
    let shop = service("Shop", Requirement::All, &[&web]).await?;
    fail(&web).await?;

    services::pause(&shop).await?;
    monitors::dispatch_due().await?;
    assert!(incidents_of(&shop).await?[0].resolved_at.is_none());

    services::resume(&shop).await?;
    let window = MaintenanceWindow::factory().create().await?;
    window.monitors().attach(&web).await?;
    assert!(maintenance::current().await?.covers(web.id));
    monitors::dispatch_due().await?;

    let incidents = incidents_of(&shop).await?;
    assert_eq!(incidents.len(), 1);
    assert!(incidents[0].resolved_at.is_none());

    Ok(())
}

#[laravel::test]
async fn the_scheduler_records_what_an_edit_changed(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    app.freeze_time();
    let (one, two) = (monitor("Web 1").await?, monitor("Web 2").await?);
    let shop = service("Shop", Requirement::All, &[&one, &two]).await?;
    let edited_at = shop.updated_at;
    fail(&two).await?;
    app.travel(1.minute());

    ServiceRoleMember::query()
        .filter(ServiceRoleMember::monitor_id.eq(two.id))
        .delete()
        .await?;
    monitors::dispatch_due().await?;

    assert!(incidents_of(&shop).await?[0].resolved_at.is_some());
    let shop = Service::find_or_fail(shop.id).await?;
    assert_eq!(shop.updated_at, edited_at, "recording is no edit");

    Ok(())
}

#[laravel::test]
async fn recording_again_without_a_change_adds_nothing(_app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    let (node, web) = (monitor("Node").await?, monitor("Web").await?);
    let database = service("Database", Requirement::All, &[&node]).await?;
    let webshop = service("Webshop", Requirement::All, &[&web]).await?;
    needs(&webshop, &database, Impact::Critical).await?;
    fail(&node).await?;

    for _ in 0..3 {
        service_incidents::sync().await?;
    }

    assert_eq!(incidents_of(&database).await?.len(), 1);
    assert_eq!(events_of(&database).await?, ["service.down"]);
    assert_eq!(AffectedService::query().count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn the_list_shows_an_outage_once_and_a_monitor_that_stays_down_after_it(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    app.freeze_time();
    let viewer = User::factory().viewer().create().await?;
    let (one, two) = (monitor("Web 1").await?, monitor("Web 2").await?);
    service("Shop", Requirement::Redundant, &[&one, &two]).await?;
    fail(&one).await?;
    app.travel(1.minute());
    fail(&two).await?;

    for url in ["/incidents", "/incidents?open=true"] {
        app.get(url)
            .acting_as(&viewer)
            .await
            .assert_inertia()
            .has_count("incidents", 1)
            .equals("incidents.0.service.name", "Shop")
            .equals("incidents.0.monitors", json!(["Web 1", "Web 2"]))
            .equals("openCount", 1);
    }

    app.get(format!("/incidents?monitor={}", one.id))
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("incidents", 1)
        .equals("incidents.0.monitor.name", "Web 1");

    app.travel(1.minute());
    pass(&two).await?;

    app.get("/incidents?open=true")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("incidents", 1)
        .equals("incidents.0.monitor.name", "Web 1")
        .equals("openCount", 1);

    fail(&two).await?;

    app.get("/incidents")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("incidents", 1)
        .equals("incidents.0.monitors", json!(["Web 1", "Web 2"]));

    Ok(())
}

#[laravel::test]
async fn a_service_is_measured_from_when_its_incidents_were_first_recorded(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    app.freeze_time();
    let web = monitor("Web").await?;
    let mut shop = service("Shop", Requirement::All, &[&web]).await?;
    update!(shop {
        measured_since: laravel::now().minus(4.hours())
    })
    .await?;

    fail(&web).await?;
    app.travel(4.hours());

    assert_eq!(uptime_of(&shop).await?, 0.5);

    Ok(())
}

#[test]
fn outages_that_touch_are_one() {
    let at = |second| Timestamp::from_second(second).expect("a moment");
    let outage = |started_at, ended_at: Option<i64>| Outage {
        started_at: at(started_at),
        ended_at: ended_at.map(at),
    };

    assert_eq!(uptime::merged(vec![]), []);
    assert_eq!(
        uptime::merged(vec![outage(50, Some(60)), outage(10, Some(40)), outage(15, Some(20))]),
        [outage(10, Some(40)), outage(50, Some(60))]
    );
    assert_eq!(
        uptime::merged(vec![outage(10, Some(20)), outage(20, Some(30))]),
        [outage(10, Some(30))]
    );
    assert_eq!(
        uptime::merged(vec![outage(10, None), outage(20, Some(30))]),
        [outage(10, None)]
    );
}
