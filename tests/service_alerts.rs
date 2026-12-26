use app::actions::alerts::{Alert, Outage, ServiceNews};
use app::actions::probes::Outcome;
use app::actions::{monitors, service_incidents, services};
use app::automations::catalog::NodeKind;
use app::automations::flows::{self, NewFlow};
use app::automations::templates::Chain;
use app::jobs::SendAlert;
use app::mail::AlertMail;
use app::models::{
    ChannelConfig, Flow, FlowOrigin, FlowRun, FlowRunStep, Impact, Incident, Monitor, MonitorStatus,
    NotificationChannel, RecordedEvent, Requirement, RunMode, RunStatus, Service, ServiceDependency, ServiceRole,
    ServiceRoleMember, StepStatus, User,
};
use laravel::http::client::{self, Request};
use laravel::mail;
use laravel::model::{create, update};
use laravel::queue::{self, Pushed};
use laravel::testing::prelude::*;
use serde_json::Value;

/// A monitor that goes down on its first failure, so a test needs one check per change.
async fn monitor(name: &str) -> laravel::Result<Monitor> {
    create!(Monitor::factory() { name, status: MonitorStatus::Up, retries: 0 }).await
}

async fn role(
    service: &Service,
    name: &str,
    impact: Impact,
    requirement: Requirement,
    monitors: &[&Monitor],
) -> laravel::Result<()> {
    let role = create!(ServiceRole::factory() { service_id: service.id, name, impact, requirement }).await?;

    for monitor in monitors {
        create!(ServiceRoleMember {
            service_role_id: role.id,
            monitor_id: monitor.id
        })
        .await?;
    }

    service_incidents::sync().await
}

/// A service with one critical role that needs all of these monitors.
async fn service(name: &str, part: &str, monitors: &[&Monitor]) -> laravel::Result<Service> {
    let service = create!(Service::factory() { name }).await?;
    role(&service, part, Impact::Critical, Requirement::All, monitors).await?;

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

async fn fail(monitor: &Monitor) -> laravel::Result<()> {
    monitors::record(Monitor::find_or_fail(monitor.id).await?, Outcome::down("Timed out")).await?;

    Ok(())
}

async fn pass(monitor: &Monitor) -> laravel::Result<()> {
    monitors::record(Monitor::find_or_fail(monitor.id).await?, Outcome::up(None, None)).await?;

    Ok(())
}

/// Lets the flows that wait act on the time that has passed.
async fn wake(app: &Application) {
    app.command("workflow:recover").await.assert_successful();
}

fn event(name: &'static str) -> impl Fn(&Pushed<SendAlert>) -> bool {
    move |job| job.alert.event == name
}

/// A published flow that starts on `trigger` and alerts these channels.
async fn listening(name: &str, trigger: NodeKind, scope: Value) -> laravel::Result<Flow> {
    let mut chain = Chain::default();
    chain.add("trigger", trigger, Some(json!({ "scope": scope })));
    chain.add("notify", NodeKind::Notify, None);

    let mut flow = flows::create(NewFlow {
        name: name.into(),
        graph: chain.into_graph(),
        origin: FlowOrigin::Custom,
        template_key: None,
        created_by: None,
    })
    .await?;
    assert!(flows::publish(&mut flow, None).await?.is_ok(), "the graph has issues");

    Ok(flow)
}

async fn started() -> laravel::Result<Vec<String>> {
    let ids = FlowRun::query().pluck(FlowRun::flow_id).await?;
    let mut names = Flow::query().filter(Flow::id.is_in(ids)).pluck(Flow::name).await?;
    names.sort();

    Ok(names)
}

#[laravel::test]
async fn an_outage_is_told_once_at_the_cause_beside_the_monitors_own_alerts(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let queue = queue::fake().only::<SendAlert>();
    NotificationChannel::factory().create().await?;
    let (server, web) = (monitor("db-1").await?, monitor("web-1").await?);
    let database = service("Database", "Primary", &[&server]).await?;
    let shop = service("Webshop", "Web", &[&web]).await?;
    needs(&shop, &database).await?;

    fail(&server).await?;

    queue.assert_pushed_times::<SendAlert>(2);
    queue.assert_pushed_where::<SendAlert>(event("monitor.down"));
    queue.assert_pushed_where::<SendAlert>(|job| {
        job.alert.event == "service.down"
            && job.alert.title == "Database is down"
            && job.alert.body == "Primary down. Also affected: Webshop."
            && job.alert.incident_id.is_some()
            && job
                .alert
                .url
                .as_deref()
                .is_some_and(|url| url.ends_with(&format!("/services/{}", database.id)))
    });

    app.travel(10.minutes());
    pass(&server).await?;

    queue.assert_pushed_times::<SendAlert>(4);
    queue.assert_pushed_where::<SendAlert>(|job| {
        job.alert.event == "service.up"
            && job.alert.title == "Database is up again"
            && job.alert.body == "Recovered after 10m."
    });

    Ok(())
}

#[laravel::test]
async fn an_outage_that_soon_returns_is_told_again(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let queue = queue::fake().only::<SendAlert>();
    NotificationChannel::factory().create().await?;
    let web = monitor("web-1").await?;
    service("Webshop", "Web", &[&web]).await?;

    fail(&web).await?;
    app.travel(2.minutes());
    pass(&web).await?;
    app.travel(2.minutes());
    fail(&web).await?;

    let about_service = queue
        .pushed::<SendAlert>()
        .iter()
        .filter(|job| job.alert.event.starts_with("service."))
        .count();
    assert_eq!(about_service, 3, "down, up and down again");

    Ok(())
}

#[laravel::test]
async fn reminders_follow_the_shortest_interval_and_stop_on_recovery(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let queue = queue::fake().only::<SendAlert>();
    NotificationChannel::factory().create().await?;
    let (mut one, mut two) = (monitor("web-1").await?, monitor("web-2").await?);
    update!(one {
        reminder_minutes: Some(60)
    })
    .await?;
    update!(two {
        reminder_minutes: Some(30)
    })
    .await?;
    service("Webshop", "Web", &[&one, &two]).await?;

    // The first monitor reminds of itself every hour, so what comes after half an hour is the service.
    fail(&one).await?;
    app.travel(30.minutes());
    wake(&app).await;

    queue.assert_pushed_times::<SendAlert>(3);
    queue.assert_pushed_where::<SendAlert>(|job| {
        job.alert.event == "service.still_down" && job.alert.body == "Down for 30m. Web down."
    });

    pass(&one).await?;
    queue.assert_pushed_times::<SendAlert>(5);
    app.travel(3.hours());
    wake(&app).await;
    queue.assert_pushed_times::<SendAlert>(5);

    Ok(())
}

#[laravel::test]
async fn a_degraded_service_sends_a_warning_and_its_end(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let queue = queue::fake().only::<SendAlert>();
    NotificationChannel::factory().create().await?;
    let (web, cache) = (monitor("web-1").await?, monitor("cache-1").await?);
    let shop = service("Webshop", "Web", &[&web]).await?;
    role(&shop, "Cache", Impact::Supporting, Requirement::All, &[&cache]).await?;

    fail(&cache).await?;

    queue.assert_pushed_where::<SendAlert>(|job| {
        job.alert.event == "service.degraded"
            && job.alert.title == "Webshop is degraded"
            && job.alert.body == "Cache down. The service still works, but not fully."
            && job.alert.is_warning()
            && job.alert.incident_id.is_none()
    });
    queue.assert_not_pushed_where::<SendAlert>(event("service.down"));

    app.travel(5.minutes());
    pass(&cache).await?;

    queue.assert_pushed_where::<SendAlert>(|job| {
        job.alert.event == "service.up"
            && job.alert.title == "Webshop is back to normal"
            && job.alert.body == "It took 5m."
    });

    Ok(())
}

#[laravel::test]
async fn a_service_that_gets_worse_is_not_said_to_be_back_to_normal(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let queue = queue::fake().only::<SendAlert>();
    NotificationChannel::factory().create().await?;
    let (web, cache) = (monitor("web-1").await?, monitor("cache-1").await?);
    let shop = service("Webshop", "Web", &[&web]).await?;
    role(&shop, "Cache", Impact::Supporting, Requirement::All, &[&cache]).await?;

    fail(&cache).await?;
    app.travel(5.minutes());
    fail(&web).await?;

    queue.assert_pushed_where::<SendAlert>(event("service.down"));
    queue.assert_not_pushed_where::<SendAlert>(event("service.up"));

    Ok(())
}

async fn redundant(monitors: &[&Monitor]) -> laravel::Result<Service> {
    let service = create!(Service::factory() { name: "Webshop" }).await?;
    role(&service, "Web", Impact::Critical, Requirement::Redundant, monitors).await?;

    Ok(service)
}

#[laravel::test]
async fn a_service_at_risk_warns_only_when_it_lasts(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let queue = queue::fake().only::<SendAlert>();
    NotificationChannel::factory().create().await?;
    let (one, two) = (monitor("web-1").await?, monitor("web-2").await?);
    redundant(&[&one, &two]).await?;

    fail(&one).await?;
    app.travel(10.minutes());
    pass(&one).await?;
    app.travel(1.hour());
    wake(&app).await;
    queue.assert_not_pushed_where::<SendAlert>(|job| job.alert.event.starts_with("service."));

    fail(&one).await?;
    app.travel(14.minutes());
    wake(&app).await;
    queue.assert_not_pushed_where::<SendAlert>(event("service.at_risk"));
    app.travel(1.minute());
    wake(&app).await;
    queue.assert_pushed_where::<SendAlert>(|job| {
        job.alert.event == "service.at_risk"
            && job.alert.body
                == "Web without a spare. Everything still works, but the next failure can take the service down."
    });

    Ok(())
}

#[laravel::test]
async fn a_part_that_keeps_failing_shortly_does_not_start_the_wait_over(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let queue = queue::fake().only::<SendAlert>();
    NotificationChannel::factory().create().await?;
    let (one, two) = (monitor("web-1").await?, monitor("web-2").await?);
    redundant(&[&one, &two]).await?;
    let warnings = || {
        queue
            .pushed::<SendAlert>()
            .iter()
            .filter(|job| job.alert.event == "service.at_risk")
            .count()
    };

    // At risk at 0, 6 and 12 minutes, each time for four.
    for _ in 0..2 {
        fail(&one).await?;
        app.travel(4.minutes());
        pass(&one).await?;
        app.travel(2.minutes());
    }
    fail(&one).await?;
    wake(&app).await;
    assert_eq!(warnings(), 0);

    app.travel(3.minutes());
    wake(&app).await;
    assert_eq!(warnings(), 1, "fifteen minutes after it began");

    // It was told, so the next failure waits its full time again.
    app.travel(1.minute());
    pass(&one).await?;
    app.travel(2.minutes());
    fail(&one).await?;
    app.travel(5.minutes());
    wake(&app).await;
    assert_eq!(warnings(), 1);

    Ok(())
}

#[laravel::test]
async fn a_spare_that_is_paused_is_nothing_to_warn_about(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let queue = queue::fake().only::<SendAlert>();
    NotificationChannel::factory().create().await?;
    let (mut one, two) = (monitor("web-1").await?, monitor("web-2").await?);
    redundant(&[&one, &two]).await?;

    update!(one { paused: true }).await?;
    service_incidents::sync().await?;
    app.travel(1.hour());
    wake(&app).await;

    queue.assert_nothing_pushed();

    Ok(())
}

#[laravel::test]
async fn a_flow_about_services_starts_for_those_in_scope_and_those_dragged_along(
    _app: Application,
) -> laravel::Result<()> {
    let _queue = queue::fake().only::<SendAlert>();
    Flow::query().delete().await?;
    let (server, web, mail) = (
        monitor("db-1").await?,
        monitor("web-1").await?,
        monitor("mail-1").await?,
    );
    let database = service("Database", "Primary", &[&server]).await?;
    let shop = service("Webshop", "Web", &[&web]).await?;
    let post = service("Mail", "Server", &[&mail]).await?;
    needs(&shop, &database).await?;

    let of = |service: &Service| json!({ "kind": "service", "ids": [service.id] });
    listening("all", NodeKind::ServiceDown, json!({ "kind": "all" })).await?;
    listening("database", NodeKind::ServiceDown, of(&database)).await?;
    listening("shop", NodeKind::ServiceDown, of(&shop)).await?;
    listening("mail", NodeKind::ServiceDown, of(&post)).await?;
    listening("monitors of the database", NodeKind::MonitorDown, of(&database)).await?;
    listening("monitors of the shop", NodeKind::MonitorDown, of(&shop)).await?;

    fail(&server).await?;

    assert_eq!(
        started().await?,
        ["all", "database", "monitors of the database", "shop"]
    );

    Ok(())
}

#[laravel::test]
async fn deleting_a_service_stops_the_runs_about_it(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let queue = queue::fake().only::<SendAlert>();
    NotificationChannel::factory().create().await?;
    let (one, two) = (monitor("web-1").await?, monitor("web-2").await?);
    let shop = redundant(&[&one, &two]).await?;
    fail(&one).await?;
    let run = FlowRun::query()
        .filter(FlowRun::service_id.eq(shop.id))
        .first_or_fail()
        .await?;
    assert_eq!(run.status, RunStatus::Waiting);

    services::delete(shop).await?;

    let run = FlowRun::find_or_fail(run.id).await?;
    assert_eq!(run.status, RunStatus::Cancelled);
    assert_eq!(run.reason.as_deref(), Some("service_deleted"));
    app.travel(1.hour());
    wake(&app).await;
    queue.assert_not_pushed_where::<SendAlert>(|job| job.alert.event.starts_with("service."));

    Ok(())
}

#[laravel::test]
async fn a_flow_about_services_can_be_tested_on_a_made_up_event(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let user = User::factory().create().await?;
    NotificationChannel::factory().create().await?;
    let flow = Flow::query()
        .filter(Flow::name.eq("Service at risk"))
        .first_or_fail()
        .await?;
    let try_out = async || {
        app.post(format!("/automations/{}/test-runs", flow.id))
            .acting_as(&user)
            .json(json!({ "event_type": "trigger.service_at_risk" }))
            .await
    };

    try_out().await.assert_invalid(&["event_id"]);

    let web = monitor("web-1").await?;
    let shop = service("Webshop", "Web", &[&web]).await?;
    try_out().await.assert_redirect();

    let run = FlowRun::query().first_or_fail().await?;
    assert_eq!(run.mode, RunMode::Test);
    assert_eq!(run.status, RunStatus::Completed);
    assert_eq!(run.service_id, Some(shop.id));
    queue.assert_nothing_pushed();
    let made_up = RecordedEvent::find_or_fail(run.event_id).await?;
    assert_eq!(made_up.subject_type, "sample");

    app.get(format!("/automations/{}/runs/{}", flow.id, run.id))
        .acting_as(&user)
        .await
        .assert_ok();

    Ok(())
}

#[laravel::test]
async fn a_trigger_about_services_takes_no_scope_or_condition_only_monitors_have(
    _app: Application,
) -> laravel::Result<()> {
    let web = monitor("web-1").await?;
    let mut chain = Chain::default();
    chain.add(
        "trigger",
        NodeKind::ServiceDown,
        Some(json!({ "scope": { "kind": "monitor", "ids": [web.id] } })),
    );
    chain.add(
        "check",
        NodeKind::Condition,
        Some(json!({
            "match": "all",
            "rules": [{ "field": "monitor_kind", "operator": "in", "value": ["http"] }]
        })),
    );
    chain.add("notify", NodeKind::Notify, None);

    let issues = flows::issues(&chain.into_graph()).await?;
    let about: Vec<Option<&str>> = issues.iter().map(|issue| issue.node_id.as_deref()).collect();

    assert!(issues.iter().all(|issue| issue.code == "invalid_config"));
    assert!(about.contains(&Some("trigger")) && about.contains(&Some("check")));

    Ok(())
}

#[laravel::test]
async fn a_warning_looks_and_weighs_less_than_an_outage(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let mail = mail::fake();
    let shop = create!(Service::factory() { name: "Webshop" }).await?;
    let outage = Outage {
        incident_id: None,
        cause: Some("Web without a spare".into()),
        started_at: laravel::now().timestamp().minus(20.minutes()),
        resolved_at: None,
    };
    let configs = [
        ChannelConfig::Pagerduty {
            routing_key: "R0UTING".into(),
        },
        ChannelConfig::Email {
            to: "ops@example.com".into(),
        },
    ];

    for config in configs {
        let channel = NotificationChannel::factory().sending_to(config).create().await?;

        for news in [ServiceNews::AtRisk, ServiceNews::BackToNormal] {
            app.job(SendAlert {
                channel_id: channel.id,
                alert: Alert::service(&shop, news, &outage, "")?,
                delivery_id: None,
            })
            .await
            .assert_succeeded();
        }
    }

    // Without an incident to share, the service itself ties the end to the warning.
    let key = format!("uppybase-service-{}", shop.id);
    http.assert_sent(|request: &Request| {
        request.data()["event_action"] == "trigger"
            && request.data()["dedup_key"] == key
            && request.data()["payload"]["severity"] == "warning"
            && request.data()["payload"]["source"] == "Webshop"
    });
    http.assert_sent(|request: &Request| {
        request.data()["event_action"] == "resolve" && request.data()["dedup_key"] == key
    });
    mail.assert_sent_where::<AlertMail>(|sent| {
        let html = sent.html().unwrap_or_default();

        html.contains("Webshop is at risk")
            && html.contains("u-badge-warning")
            && html.contains("View service")
            && html.contains(&format!("/services/{}", shop.id))
    });
    mail.assert_sent_where::<AlertMail>(|sent| {
        let html = sent.html().unwrap_or_default();

        html.contains("Webshop is back to normal") && html.contains("u-badge-up")
    });

    Ok(())
}

fn about_services(queue: &queue::QueueFake) -> Vec<String> {
    queue
        .pushed::<SendAlert>()
        .iter()
        .filter(|job| job.alert.event.starts_with("service."))
        .map(|job| job.alert.event.clone())
        .collect()
}

#[laravel::test]
async fn a_muted_service_is_silent_while_its_monitors_still_alert(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let queue = queue::fake().only::<SendAlert>();
    NotificationChannel::factory().create().await?;
    let mut web = monitor("web-1").await?;
    update!(web {
        reminder_minutes: Some(30)
    })
    .await?;
    let mut shop = service("Webshop", "Web", &[&web]).await?;
    services::mute(&mut shop).await?;

    fail(&web).await?;
    app.travel(2.hours());
    wake(&app).await;
    pass(&web).await?;

    assert!(about_services(&queue).is_empty());
    queue.assert_pushed_where::<SendAlert>(event("monitor.down"));
    queue.assert_pushed_where::<SendAlert>(event("monitor.up"));
    let incident = Incident::query()
        .filter(Incident::service_id.eq(shop.id))
        .first_or_fail()
        .await?;
    assert!(incident.resolved_at.is_some(), "its incidents go on");

    // What was over before it was unmuted is not told anymore.
    services::unmute(&mut shop).await?;
    app.travel(1.hour());
    wake(&app).await;
    assert!(about_services(&queue).is_empty());

    Ok(())
}

#[laravel::test]
async fn an_outage_that_outlasts_the_mute_is_told_after_it(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let queue = queue::fake().only::<SendAlert>();
    NotificationChannel::factory().create().await?;
    let web = monitor("web-1").await?;
    let mut shop = service("Webshop", "Web", &[&web]).await?;
    services::mute(&mut shop).await?;
    fail(&web).await?;
    app.travel(20.minutes());
    wake(&app).await;
    assert!(about_services(&queue).is_empty());

    services::unmute(&mut shop).await?;
    app.travel(5.minutes());
    wake(&app).await;

    assert_eq!(about_services(&queue), ["service.down"]);

    Ok(())
}

#[laravel::test]
async fn muting_halfway_stops_the_reminders_and_the_end_of_a_warning(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let queue = queue::fake().only::<SendAlert>();
    NotificationChannel::factory().create().await?;
    let (mut web, cache) = (monitor("web-1").await?, monitor("cache-1").await?);
    update!(web {
        reminder_minutes: Some(30)
    })
    .await?;
    let mut shop = service("Webshop", "Web", &[&web]).await?;
    let mut other = service("Portal", "Web", &[]).await?;
    role(&other, "Cache", Impact::Supporting, Requirement::All, &[&cache]).await?;

    fail(&web).await?;
    fail(&cache).await?;
    assert_eq!(about_services(&queue).len(), 2, "one down, one degraded");

    services::mute(&mut shop).await?;
    services::mute(&mut other).await?;
    app.travel(30.minutes());
    wake(&app).await;
    pass(&cache).await?;

    assert_eq!(about_services(&queue).len(), 2);
    let reasons = FlowRunStep::query()
        .filter(FlowRunStep::status.eq(StepStatus::Skipped))
        .pluck(FlowRunStep::output)
        .await?;
    assert_eq!(reasons.len(), 2, "a reminder and the end of the warning");
    assert!(
        reasons
            .iter()
            .all(|output| output.as_ref().is_some_and(|output| output["reason"] == "muted"))
    );

    Ok(())
}

#[laravel::test]
async fn a_muted_service_that_is_dragged_along_starts_no_flow_of_its_own(_app: Application) -> laravel::Result<()> {
    let _queue = queue::fake().only::<SendAlert>();
    Flow::query().delete().await?;
    let (server, web) = (monitor("db-1").await?, monitor("web-1").await?);
    let database = service("Database", "Primary", &[&server]).await?;
    let mut shop = service("Webshop", "Web", &[&web]).await?;
    needs(&shop, &database).await?;
    let of = |service: &Service| json!({ "kind": "service", "ids": [service.id] });
    listening("database", NodeKind::ServiceDown, of(&database)).await?;
    listening("shop", NodeKind::ServiceDown, of(&shop)).await?;
    services::mute(&mut shop).await?;

    fail(&server).await?;

    assert_eq!(started().await?, ["database"]);

    Ok(())
}
