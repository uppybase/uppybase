use app::automations::catalog::NodeKind;
use app::automations::events::{self, EventType};
use app::automations::flows::{self, NewFlow};
use app::automations::matching;
use app::automations::templates::Chain;
use app::jobs::{MatchFlows, SendAlert};
use app::mail::AlertingFailed;
use app::models::{
    Flow, FlowOrigin, FlowRun, Incident, Monitor, MonitorEnvironment, MonitorGroup, MonitorStatus, NotificationChannel,
    RecordedEvent, RunStatus, Service, ServiceRole, ServiceRoleMember, Tag, User,
};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::{mail, queue};
use serde_json::Value;

/// A published flow that alerts the monitor's channels when a monitor in this scope goes down.
async fn watching(name: &str, scope: Value) -> laravel::Result<Flow> {
    let mut chain = Chain::default();
    chain.add("trigger", NodeKind::MonitorDown, Some(json!({ "scope": scope })));
    chain.add(
        "notify",
        NodeKind::Notify,
        Some(json!({ "targets": { "kind": "monitor_channels" }, "message": null })),
    );

    publish(name, chain).await
}

async fn publish(name: &str, chain: Chain) -> laravel::Result<Flow> {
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

async fn go_down(app: &Application, monitor: &Monitor) -> laravel::Result<RecordedEvent> {
    let incident = create!(Incident {
        monitor,
        started_at: laravel::now(),
    })
    .await?;
    let event = events::store(EventType::MonitorDown, monitor, Some(&incident)).await?;

    app.job(MatchFlows { event_id: event.id }).await.assert_succeeded();

    Ok(event)
}

async fn flows_started_by(event: &RecordedEvent) -> laravel::Result<Vec<String>> {
    let ids = FlowRun::query()
        .filter(FlowRun::event_id.eq(event.id))
        .pluck(FlowRun::flow_id)
        .await?;
    let mut names = Flow::query().filter(Flow::id.is_in(ids)).pluck(Flow::name).await?;
    names.sort();

    Ok(names)
}

#[laravel::test]
async fn an_event_starts_the_flows_whose_scope_takes_its_monitor_in(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake().only::<SendAlert>();
    Flow::query().delete().await?;
    let group = MonitorGroup::factory().create().await?;
    let environment = MonitorEnvironment::factory().create().await?;
    let tag = create!(Tag { name: "production" }).await?;
    let other_tag = create!(Tag { name: "internal" }).await?;

    let plain = create!(Monitor::factory() { status: MonitorStatus::Down }).await?;
    let grouped = create!(Monitor::factory() { status: MonitorStatus::Down, group_id: Some(group.id) }).await?;
    let staged =
        create!(Monitor::factory() { status: MonitorStatus::Down, environment_id: Some(environment.id) }).await?;
    let tagged = create!(Monitor::factory() { status: MonitorStatus::Down }).await?;
    tagged.tags().attach([&tag, &other_tag]).await?;

    watching("everything", json!({ "kind": "all" })).await?;
    watching("the plain one", json!({ "kind": "monitor", "ids": [plain.id] })).await?;
    watching("the group", json!({ "kind": "group", "ids": [group.id] })).await?;
    watching(
        "the environment",
        json!({ "kind": "environment", "ids": [environment.id] }),
    )
    .await?;
    // Both of its tags are on the tagged monitor, and it still starts once.
    watching("the tags", json!({ "kind": "tag", "ids": [tag.id, other_tag.id] })).await?;

    assert_eq!(
        flows_started_by(&go_down(&app, &plain).await?).await?,
        ["everything", "the plain one"]
    );
    assert_eq!(
        flows_started_by(&go_down(&app, &grouped).await?).await?,
        ["everything", "the group"]
    );
    assert_eq!(
        flows_started_by(&go_down(&app, &staged).await?).await?,
        ["everything", "the environment"]
    );
    assert_eq!(
        flows_started_by(&go_down(&app, &tagged).await?).await?,
        ["everything", "the tags"]
    );

    Ok(())
}

#[laravel::test]
async fn a_flow_runs_once_per_incident_however_often_the_event_is_matched(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    Flow::query().delete().await?;
    NotificationChannel::factory().create().await?;
    watching("everything", json!({ "kind": "all" })).await?;
    let monitor = create!(Monitor::factory() { status: MonitorStatus::Down }).await?;

    let event = go_down(&app, &monitor).await?;
    app.job(MatchFlows { event_id: event.id }).await.assert_succeeded();

    // A second event about the same incident does not start the flow again either.
    let incident = monitor.incidents().first_or_fail().await?;
    let again = events::store(EventType::MonitorDown, &monitor, Some(&incident)).await?;
    app.job(MatchFlows { event_id: again.id }).await.assert_succeeded();

    app.assert_database_count("flow_runs", 1).await;
    queue.assert_pushed_times::<SendAlert>(1);
    assert_eq!(FlowRun::query().first_or_fail().await?.status, RunStatus::Completed);

    Ok(())
}

#[laravel::test]
async fn only_enabled_published_flows_are_started(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let mail = mail::fake();
    Flow::query().delete().await?;
    let admin = User::factory().create().await?;
    User::factory().viewer().create().await?;
    NotificationChannel::factory().create().await?;
    let mut off = watching("turned off", json!({ "kind": "all" })).await?;
    flows::enable(&mut off, false, None).await?;
    let mut archived = watching("archived", json!({ "kind": "all" })).await?;
    flows::archive(&mut archived, None).await?;
    let monitor = create!(Monitor::factory() { name: "API", status: MonitorStatus::Down }).await?;

    go_down(&app, &monitor).await?;

    app.assert_database_count("flow_runs", 0).await;
    queue.assert_nothing_pushed();
    // Nobody hears of the outage, so the admins are told that much.
    mail.assert_queued_times::<AlertingFailed>(1);
    mail.assert_queued_where::<AlertingFailed>(|sent| {
        sent.has_to(&admin.email) && sent.subject() == "Nobody was alerted that API is down"
    });

    Ok(())
}

#[laravel::test]
async fn a_monitor_that_recovered_meanwhile_needs_no_warning(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    Flow::query().delete().await?;
    User::factory().create().await?;
    let mut monitor = create!(Monitor::factory() { status: MonitorStatus::Down }).await?;
    let incident = create!(Incident {
        monitor: &monitor,
        started_at: laravel::now(),
    })
    .await?;
    let event = events::store(EventType::MonitorDown, &monitor, Some(&incident)).await?;
    update!(monitor {
        status: MonitorStatus::Up
    })
    .await?;

    app.job(MatchFlows { event_id: event.id }).await.assert_succeeded();

    mail.assert_queued_times::<AlertingFailed>(0);

    Ok(())
}

#[laravel::test]
async fn an_outage_nobody_hears_of_is_one_warning_however_often_it_is_matched(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    User::factory().create().await?;
    Flow::query().delete().await?;
    let monitor = create!(Monitor::factory() { status: MonitorStatus::Down }).await?;

    let event = go_down(&app, &monitor).await?;
    app.job(MatchFlows { event_id: event.id }).await.assert_succeeded();

    mail.assert_queued_times::<AlertingFailed>(1);

    Ok(())
}

#[laravel::test]
async fn an_event_about_something_other_than_a_monitor_starts_no_monitor_flow(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    watching("Everything", json!({ "kind": "all" })).await?;
    NotificationChannel::factory().create().await?;
    let monitor = create!(Monitor::factory() { status: MonitorStatus::Down }).await?;
    let event = create!(RecordedEvent {
        kind: EventType::MonitorDown.name(),
        subject_type: "service",
        subject_id: Some(monitor.id),
        payload: json!({}),
        occurred_at: laravel::now(),
    })
    .await?;

    app.job(MatchFlows { event_id: event.id }).await.assert_succeeded();

    assert!(flows_started_by(&event).await?.is_empty());
    queue.assert_not_pushed::<SendAlert>();

    Ok(())
}

/// `silent_monitors` answers for every monitor at once what `alerting_triggers_for` answers for one.
async fn assert_silent(names: &[&str]) -> laravel::Result<()> {
    let mut one_by_one = Vec::new();
    for monitor in Monitor::query()
        .filter(Monitor::paused.eq(false))
        .order_by(Monitor::name.asc())
        .get()
        .await?
    {
        if matching::alerting_triggers_for(EventType::MonitorDown, &monitor)
            .await?
            .is_empty()
        {
            one_by_one.push(monitor.name);
        }
    }
    let at_once: Vec<String> = matching::silent_monitors()
        .await?
        .into_iter()
        .map(|monitor| monitor.name)
        .collect();

    assert_eq!(at_once, one_by_one);
    assert_eq!(at_once, names);

    Ok(())
}

#[laravel::test]
async fn the_monitors_nobody_hears_of_are_those_no_scope_takes_in(_app: Application) -> laravel::Result<()> {
    Flow::query().delete().await?;
    let group = MonitorGroup::factory().create().await?;
    let environment = MonitorEnvironment::factory().create().await?;
    let tag = create!(Tag { name: "production" }).await?;
    let other_tag = create!(Tag { name: "internal" }).await?;
    let service = Service::factory().create().await?;
    let role = create!(ServiceRole::factory() { service_id: service.id }).await?;

    let alone = create!(Monitor::factory() { name: "alone" }).await?;
    create!(Monitor::factory() { name: "grouped", group_id: Some(group.id) }).await?;
    create!(Monitor::factory() { name: "loose" }).await?;
    create!(Monitor::factory().paused() { name: "paused" }).await?;
    let serving = create!(Monitor::factory() { name: "serving" }).await?;
    create!(ServiceRoleMember {
        service_role_id: role.id,
        monitor_id: serving.id
    })
    .await?;
    create!(Monitor::factory() { name: "staged", environment_id: Some(environment.id) }).await?;
    let tagged = create!(Monitor::factory() { name: "tagged" }).await?;
    tagged.tags().attach([&tag, &other_tag]).await?;

    assert_silent(&["alone", "grouped", "loose", "serving", "staged", "tagged"]).await?;

    watching("alone", json!({ "kind": "monitor", "ids": [alone.id] })).await?;
    assert_silent(&["grouped", "loose", "serving", "staged", "tagged"]).await?;

    watching("group", json!({ "kind": "group", "ids": [group.id] })).await?;
    assert_silent(&["loose", "serving", "staged", "tagged"]).await?;

    watching("environment", json!({ "kind": "environment", "ids": [environment.id] })).await?;
    assert_silent(&["loose", "serving", "tagged"]).await?;

    let mut tags = watching("tag", json!({ "kind": "tag", "ids": [other_tag.id] })).await?;
    assert_silent(&["loose", "serving"]).await?;

    watching("service", json!({ "kind": "service", "ids": [service.id] })).await?;
    assert_silent(&["loose"]).await?;

    // One that is switched off alerts nobody...
    flows::enable(&mut tags, false, None).await?;
    assert_silent(&["loose", "tagged"]).await?;

    // ...and neither does one that only writes to visitors.
    let mut chain = Chain::default();
    chain.add(
        "trigger",
        NodeKind::MonitorDown,
        Some(json!({ "scope": { "kind": "all" } })),
    );
    chain.add("subscribers", NodeKind::NotifySubscribers, None);
    publish("visitors", chain).await?;
    assert_silent(&["loose", "tagged"]).await?;

    watching("everything", json!({ "kind": "all" })).await?;
    assert_silent(&[]).await
}
