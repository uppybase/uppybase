use app::actions::probes::Outcome;
use app::actions::{monitors, service_incidents, status_pages, uptime};
use app::jobs::SendAlert;
use app::models::{
    ApiKey, Impact, Incident, IncidentMessage, Monitor, MonitorStatus, NotificationChannel, PageService,
    ReportedStatus, Requirement, Service, ServiceDependency, ServiceRole, ServiceRoleMember, StatusPage, User,
};
use laravel::model::{create, update};
use laravel::queue;
use laravel::testing::prelude::*;
use serde_json::Value;

/// A monitor that goes down on its first failure, so a test needs one check per change.
async fn monitor(name: &str) -> laravel::Result<Monitor> {
    create!(Monitor::factory() { name, status: MonitorStatus::Up, retries: 0 }).await
}

async fn service(name: &str, monitor: &Monitor) -> laravel::Result<Service> {
    let service = create!(Service::factory() { name }).await?;
    let role = create!(ServiceRole::factory() {
        service_id: service.id,
        name: "Web",
        impact: Impact::Critical,
        requirement: Requirement::All,
    })
    .await?;
    create!(ServiceRoleMember {
        service_role_id: role.id,
        monitor_id: monitor.id
    })
    .await?;
    service_incidents::sync().await?;

    Ok(service)
}

async fn needs(service: &Service, other: &Service) -> laravel::Result<()> {
    create!(ServiceDependency {
        service_id: service.id,
        depends_on_service_id: other.id,
        impact: Impact::Critical,
    })
    .await?;

    Ok(())
}

async fn check(monitor: &Monitor, up: bool) -> laravel::Result<()> {
    let outcome = match up {
        true => Outcome::up(None, None),
        false => Outcome::down("Timed out"),
    };
    monitors::record(Monitor::find_or_fail(monitor.id).await?, outcome).await?;

    Ok(())
}

async fn report(app: &Application, admin: &User, service: &Service, status: &str, public: bool) {
    app.post(format!("/services/{}/incidents", service.id))
        .acting_as(admin)
        .json(json!({ "status": status, "reason": "Payments are declined.", "public": public }))
        .await
        .assert_redirect();
}

async fn close(app: &Application, admin: &User, incident: &Incident) {
    app.post(format!("/incidents/{}/resolution", incident.id))
        .acting_as(admin)
        .await
        .assert_redirect();
}

async fn incidents_of(service: &Service) -> laravel::Result<Vec<Incident>> {
    Incident::query()
        .filter(Incident::service_id.eq(service.id))
        .order_by(Incident::started_at.asc())
        .get()
        .await
}

async fn uptime_of(service: &Service) -> laravel::Result<f64> {
    Ok(uptime::of_services(&[service], 30).await?[&service.id])
}

fn alerts(queue: &queue::QueueFake) -> Vec<(String, String)> {
    queue
        .pushed::<SendAlert>()
        .iter()
        .map(|job| (job.alert.event.clone(), job.alert.body.clone()))
        .collect()
}

#[laravel::test]
async fn a_service_reported_as_down_is_an_outage_like_any_other(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let queue = queue::fake().only::<SendAlert>();
    NotificationChannel::factory().create().await?;
    let admin = create!(User::factory() { name: "Ada" }).await?;
    let (web, node) = (monitor("web-1").await?, monitor("db-1").await?);
    let shop = service("Webshop", &web).await?;
    let database = service("Database", &node).await?;
    needs(&shop, &database).await?;
    app.travel(1.hour());

    report(&app, &admin, &database, "down", false).await;

    let incident = incidents_of(&database).await?.remove(0);
    assert_eq!(incident.reported_as, Some(ReportedStatus::Down));
    assert_eq!(incident.reported_by.as_deref(), Some("Ada"));
    assert_eq!(
        alerts(&queue),
        [(
            "service.down".to_owned(),
            "Payments are declined. Also affected: Webshop.".to_owned()
        )]
    );
    app.get("/services")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("services.0.status", "down")
        .equals("services.0.reported_status", "down")
        .equals("services.1.status", "down")
        .equals("services.1.cause.name", "Database");

    // Passing checks do not end it.
    app.travel(1.hour());
    check(&node, true).await?;
    service_incidents::sync().await?;
    assert!(incidents_of(&database).await?[0].resolved_at.is_none());

    close(&app, &admin, &incident).await;

    assert!(incidents_of(&database).await?[0].resolved_at.is_some());
    assert_eq!(alerts(&queue).last().unwrap().0, "service.up");
    assert_eq!(uptime_of(&database).await?, 0.5);
    assert_eq!(uptime_of(&shop).await?, 0.5);
    for event in ["incident.reported", "incident.closed"] {
        app.assert_database_has("log_entries", json!({ "event": event, "actor_name": "Ada" }))
            .await;
    }

    Ok(())
}

#[laravel::test]
async fn a_service_reported_as_degraded_alerts_but_keeps_its_uptime(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let queue = queue::fake().only::<SendAlert>();
    NotificationChannel::factory().create().await?;
    let admin = User::factory().create().await?;
    let web = monitor("web-1").await?;
    let shop = service("Webshop", &web).await?;
    app.travel(1.hour());

    report(&app, &admin, &shop, "degraded", false).await;
    app.travel(1.hour());

    let sent = alerts(&queue);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, "service.degraded");
    assert!(sent[0].1.starts_with("Payments are declined."), "{}", sent[0].1);
    assert_eq!(uptime_of(&shop).await?, 1.0);

    let incident = incidents_of(&shop).await?.remove(0);
    app.get(format!("/incidents/{}", incident.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("incident.can_close", true)
        .equals("timeline.0.kind", "reported")
        .equals("timeline.1.body", "Payments are declined.")
        .has_count("timeline", 2);

    close(&app, &admin, &incident).await;

    assert!(incidents_of(&shop).await?[0].resolved_at.is_some());
    assert_eq!(uptime_of(&shop).await?, 1.0);
    app.get("/services")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("services.0.status", "up")
        .equals("services.0.reported_status", json!(null));

    Ok(())
}

#[laravel::test]
async fn an_outage_beside_a_degraded_report_has_an_incident_and_downtime_of_its_own(
    app: Application,
) -> laravel::Result<()> {
    app.freeze_time();
    let _queue = queue::fake().only::<SendAlert>();
    let admin = User::factory().create().await?;
    let web = monitor("web-1").await?;
    let shop = service("Webshop", &web).await?;
    report(&app, &admin, &shop, "degraded", false).await;
    app.travel(1.hour());

    check(&web, false).await?;
    app.travel(1.hour());
    check(&web, true).await?;

    let incidents = incidents_of(&shop).await?;
    assert_eq!(incidents.len(), 2);
    assert!(incidents[0].resolved_at.is_none(), "the report is still open");
    assert_eq!(incidents[1].reported_as, None);
    assert!(incidents[1].resolved_at.is_some());
    assert_eq!(uptime_of(&shop).await?, 0.5);

    Ok(())
}

#[laravel::test]
async fn a_pause_does_not_end_an_outage_beside_a_degraded_report(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let _queue = queue::fake().only::<SendAlert>();
    let admin = User::factory().create().await?;
    let web = monitor("web-1").await?;
    let shop = service("Webshop", &web).await?;
    report(&app, &admin, &shop, "degraded", false).await;
    app.travel(1.minute());
    check(&web, false).await?;

    app.travel(1.minute());
    let mut paused = Monitor::find_or_fail(web.id).await?;
    update!(paused { paused: true }).await?;
    service_incidents::sync().await?;
    assert!(incidents_of(&shop).await?[1].resolved_at.is_none());

    // Closing the report says nothing about what the checks found.
    let reported = incidents_of(&shop).await?.remove(0);
    close(&app, &admin, &reported).await;
    let incidents = incidents_of(&shop).await?;
    assert!(incidents[0].resolved_at.is_some());
    assert!(incidents[1].resolved_at.is_none());

    update!(paused { paused: false }).await?;
    app.travel(1.minute());
    check(&web, true).await?;
    assert!(incidents_of(&shop).await?[1].resolved_at.is_some());

    Ok(())
}

#[laravel::test]
async fn a_reason_of_only_dots_is_kept(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake().only::<SendAlert>();
    let admin = User::factory().create().await?;
    let shop = service("Webshop", &monitor("web-1").await?).await?;

    app.post(format!("/services/{}/incidents", shop.id))
        .acting_as(&admin)
        .json(json!({ "status": "degraded", "reason": "...", "public": false }))
        .await
        .assert_redirect();

    assert_eq!(incidents_of(&shop).await?[0].cause.as_deref(), Some("..."));

    Ok(())
}

#[laravel::test]
async fn a_closed_report_goes_on_while_the_monitors_say_down(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let _queue = queue::fake().only::<SendAlert>();
    let admin = User::factory().create().await?;
    let web = monitor("web-1").await?;
    let shop = service("Webshop", &web).await?;
    report(&app, &admin, &shop, "down", false).await;
    app.travel(1.minute());
    check(&web, false).await?;
    let incident = incidents_of(&shop).await?.remove(0);

    close(&app, &admin, &incident).await;

    let incidents = incidents_of(&shop).await?;
    assert_eq!(incidents.len(), 1, "one outage");
    assert!(incidents[0].resolved_at.is_none());
    app.post(format!("/incidents/{}/resolution", incident.id))
        .acting_as(&admin)
        .await
        .assert_status(409);

    app.travel(1.minute());
    check(&web, true).await?;
    assert!(incidents_of(&shop).await?[0].resolved_at.is_some());

    Ok(())
}

#[laravel::test]
async fn a_report_at_a_paused_service_can_be_closed(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake().only::<SendAlert>();
    let admin = User::factory().create().await?;
    let mut web = monitor("web-1").await?;
    let shop = service("Webshop", &web).await?;
    update!(web { paused: true }).await?;

    report(&app, &admin, &shop, "down", false).await;
    let incident = incidents_of(&shop).await?.remove(0);
    close(&app, &admin, &incident).await;

    assert!(incidents_of(&shop).await?[0].resolved_at.is_some());

    Ok(())
}

#[laravel::test]
async fn what_the_checks_opened_can_be_written_about_but_not_closed_or_reported_again(
    app: Application,
) -> laravel::Result<()> {
    let _queue = queue::fake().only::<SendAlert>();
    let admin = User::factory().create().await?;
    let web = monitor("web-1").await?;
    let shop = service("Webshop", &web).await?;
    check(&web, false).await?;
    let incident = incidents_of(&shop).await?.remove(0);
    let of_monitor = Incident::query()
        .filter(Incident::monitor_id.eq(web.id))
        .first_or_fail()
        .await?;
    let updates = format!("/incidents/{}/updates", incident.id);

    app.post(format!("/incidents/{}/resolution", incident.id))
        .acting_as(&admin)
        .await
        .assert_status(409);
    app.post(format!("/services/{}/incidents", shop.id))
        .acting_as(&admin)
        .json(json!({ "status": "down", "reason": "Broken" }))
        .await
        .assert_invalid(&["status"]);
    app.post(&updates)
        .acting_as(&admin)
        .json(json!({ "body": "On it" }))
        .await
        .assert_redirect();
    assert!(!IncidentMessage::query().first_or_fail().await?.is_public);
    app.post(format!("/incidents/{}/updates", of_monitor.id))
        .acting_as(&admin)
        .json(json!({ "body": "On it" }))
        .await
        .assert_not_found();

    check(&web, true).await?;
    app.post(&updates)
        .acting_as(&admin)
        .json(json!({ "body": "Too late" }))
        .await
        .assert_invalid(&["body"]);

    Ok(())
}

#[laravel::test]
async fn visitors_read_only_what_is_meant_for_them(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake().only::<SendAlert>();
    let admin = User::factory().create().await?;
    let (web, node) = (monitor("web-1").await?, monitor("db-1").await?);
    let shop = service("secret-shop", &web).await?;
    let database = service("secret-database", &node).await?;
    needs(&shop, &database).await?;
    let page = create!(StatusPage::factory() { slug: "acme" }).await?;
    create!(PageService {
        status_page_id: page.id,
        service_id: shop.id,
        public_name: Some("Webshop".to_owned()),
        position: 0,
    })
    .await?;

    // Before the page is cached, so a report has to clear it.
    app.get("/status/acme")
        .await
        .assert_inertia()
        .has_count("status.reports", 0);
    report(&app, &admin, &shop, "degraded", false).await;
    app.get("/status/acme")
        .await
        .assert_inertia()
        .equals("status.services.0.status", "degraded")
        .has_count("status.reports", 0);

    let incident = incidents_of(&shop).await?.remove(0);
    let updates = format!("/incidents/{}/updates", incident.id);
    for (body, public) in [("Our provider is looking into it.", true), ("secret-notes", false)] {
        app.post(&updates)
            .acting_as(&admin)
            .json(json!({ "body": body, "public": public }))
            .await
            .assert_redirect();
    }
    let response = app.get("/status/acme").await;
    response
        .assert_inertia()
        .equals("status.reports.0.name", "Webshop")
        .equals("status.reports.0.status", "degraded")
        .has_count("status.reports.0.updates", 1)
        .equals("status.reports.0.updates.0.body", "Our provider is looking into it.");
    response.assert_dont_see("secret").assert_dont_see("Payments");

    // The message says the same about the service as the rest of the page.
    check(&web, false).await?;
    status_pages::forget_all().await?;
    app.get("/status/acme")
        .await
        .assert_inertia()
        .equals("status.services.0.status", "down")
        .equals("status.reports.0.status", "down");
    check(&web, true).await?;

    // A public message that should not have been is gone at once.
    let public = IncidentMessage::query()
        .filter(IncidentMessage::is_public.eq(true))
        .first_or_fail()
        .await?;
    app.delete(format!("{updates}/{}", public.id))
        .acting_as(&admin)
        .await
        .assert_redirect();
    app.get("/status/acme")
        .await
        .assert_inertia()
        .has_count("status.reports", 0);
    close(&app, &admin, &incident).await;

    // Trouble elsewhere shows as the status alone.
    report(&app, &admin, &database, "down", true).await;
    let response = app.get("/status/acme").await;
    response
        .assert_inertia()
        .equals("status.services.0.status", "down")
        .has_count("status.reports", 0);
    response.assert_dont_see("secret").assert_dont_see("Payments");

    Ok(())
}

#[laravel::test]
async fn a_viewer_can_read_incidents_but_not_report_write_or_close(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake().only::<SendAlert>();
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let web = monitor("web-1").await?;
    let shop = service("Webshop", &web).await?;
    let report_url = format!("/services/{}/incidents", shop.id);
    app.post(&report_url)
        .acting_as(&viewer)
        .json(json!({ "status": "down", "reason": "Broken" }))
        .await
        .assert_forbidden();

    report(&app, &admin, &shop, "down", false).await;
    let incident = incidents_of(&shop).await?.remove(0);
    let message = IncidentMessage::query().first_or_fail().await?;
    let url = format!("/incidents/{}", incident.id);

    app.get(&url).acting_as(&viewer).await.assert_ok();
    app.post(format!("{url}/resolution"))
        .acting_as(&viewer)
        .await
        .assert_forbidden();
    app.post(format!("{url}/updates"))
        .acting_as(&viewer)
        .json(json!({ "body": "Hi" }))
        .await
        .assert_forbidden();
    app.delete(format!("{url}/updates/{}", message.id))
        .acting_as(&viewer)
        .await
        .assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn an_api_client_can_report_write_and_close(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake().only::<SendAlert>();
    let admin = User::factory().create().await?;
    let token = ApiKey::generate_token();
    create!(ApiKey {
        user: &admin,
        name: "Payments bot",
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
    })
    .await?;
    let web = monitor("web-1").await?;
    let shop = service("Webshop", &web).await?;
    let report_url = format!("/api/v1/services/{}/incidents", shop.id);

    app.post(&report_url)
        .token(&token)
        .json(json!({ "status": "at_risk", "reason": "" }))
        .await
        .assert_status(422);
    let incident: Value = app
        .post(&report_url)
        .token(&token)
        .json(json!({ "status": "down", "reason": "Payments are declined" }))
        .await
        .assert_created()
        .assert_json_path("reported_as", "down")
        .assert_json_path("reported_by", "Payments bot")
        .json();
    let url = format!("/api/v1/incidents/{}", incident["id"].as_str().unwrap());

    let update: Value = app
        .post(format!("{url}/updates"))
        .token(&token)
        .json(json!({ "body": "On it", "public": true }))
        .await
        .assert_created()
        .assert_json_path("is_public", true)
        .json();
    app.get(format!("{url}/updates"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("0.body", "On it")
        .assert_json_path("1.body", "Payments are declined");
    app.delete(format!("{url}/updates/{}", update["id"].as_str().unwrap()))
        .token(&token)
        .await
        .assert_no_content();
    let closed: Value = app
        .post(format!("{url}/resolution"))
        .token(&token)
        .await
        .assert_ok()
        .json();
    assert!(closed["resolved_at"].is_string());

    Ok(())
}
