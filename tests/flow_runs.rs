use std::collections::HashMap;

use app::automations::catalog::NodeKind;
use app::automations::events::{self, EventType};
use app::automations::flows::{self, NewFlow};
use app::automations::graph::Graph;
use app::automations::matching;
use app::automations::runtime::{self, Signal};
use app::automations::templates::Chain;
use app::jobs::SendAlert;
use app::mail::AlertingFailed;
use app::models::{
    AlertDelivery, DeliveryKind, DeliveryStatus, Flow, FlowOrigin, FlowRun, FlowRunStep, Incident, MaintenanceWindow,
    Monitor, MonitorStatus, NotificationChannel, RecordedEvent, RunMode, RunStatus, StepStatus, Tag, User,
};
use app::workflows::RunFlow;
use laravel::model::{create, update};
use laravel::testing::TestRun;
use laravel::testing::prelude::*;
use laravel::{mail, queue};

const MONITOR_CHANNELS: &str = r#"{ "targets": { "kind": "monitor_channels" }, "message": null }"#;

fn config(text: &str) -> Option<serde_json::Value> {
    Some(serde_json::from_str(text).expect("valid config"))
}

/// A published flow that follows this graph, and nothing else that listens.
async fn flow(graph: Graph) -> laravel::Result<Flow> {
    Flow::query().delete().await?;

    let mut flow = flows::create(NewFlow {
        name: "Test flow".into(),
        graph,
        origin: FlowOrigin::Custom,
        template_key: None,
        created_by: None,
    })
    .await?;

    assert!(flows::publish(&mut flow, None).await?.is_ok(), "the graph has issues");

    Ok(flow)
}

async fn outage(name: &str) -> laravel::Result<(Monitor, Incident, RecordedEvent)> {
    let monitor = create!(Monitor::factory() { name, status: MonitorStatus::Down }).await?;
    let incident = create!(Incident {
        monitor: &monitor,
        cause: "Unexpected status 503",
        started_at: laravel::now(),
    })
    .await?;
    let event = events::store(EventType::MonitorDown, &monitor, Some(&incident)).await?;

    Ok((monitor, incident, event))
}

/// Starts the flow's run for the event the way matching does, but in the test's hands.
async fn start(app: &Application, flow: &Flow, event: &RecordedEvent) -> laravel::Result<(FlowRun, TestRun)> {
    let version_id = flow.published_version_id.expect("a published flow");
    let run = matching::open_run(event, flow.id, version_id)
        .await?
        .expect("a new run");
    let version = flows::published(flow).await?.expect("a published version");

    let mut workflow = app.workflow(RunFlow { flow_run_id: run.id });
    for node in matching::signalled_nodes(&version.graph) {
        workflow = workflow.claim(runtime::token(run.id, node));
    }

    Ok((run, workflow.await))
}

async fn resolve(monitor: &mut Monitor, incident: &mut Incident) -> laravel::Result<()> {
    update!(incident {
        resolved_at: laravel::now()
    })
    .await?;
    update!(monitor {
        status: MonitorStatus::Up
    })
    .await?;

    Ok(())
}

async fn status(run: &FlowRun) -> laravel::Result<RunStatus> {
    Ok(FlowRun::find_or_fail(run.id).await?.status)
}

fn down_then_notify() -> Chain {
    let mut chain = Chain::default();
    chain.add("trigger", NodeKind::MonitorDown, None);
    chain.add("notify", NodeKind::Notify, config(MONITOR_CHANNELS));

    chain
}

#[laravel::test]
async fn a_run_alerts_the_monitors_channels_and_keeps_a_trace(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let flow = flow(down_then_notify().into_graph()).await?;
    let channel = NotificationChannel::factory().create().await?;
    NotificationChannel::factory().disabled().create().await?;
    let (_, incident, event) = outage("API").await?;

    let (run, workflow) = start(&app, &flow, &event).await?;

    workflow.assert_completed();
    queue.assert_pushed_times::<SendAlert>(1);
    queue.assert_pushed_where::<SendAlert>(|job| {
        job.channel_id == channel.id
            && job.alert.event == "monitor.down"
            && job.alert.title == "API is down"
            && job.alert.body == "Unexpected status 503"
            && job.alert.incident_id == Some(incident.id)
    });

    let run = FlowRun::find_or_fail(run.id).await?;
    assert_eq!(run.status, RunStatus::Completed);
    assert!(run.finished_at.is_some() && run.workflow_run_id.is_some());

    let delivery = AlertDelivery::query().first_or_fail().await?;
    assert_eq!(delivery.kind, DeliveryKind::Alert);
    assert_eq!(delivery.status, DeliveryStatus::Queued);
    assert_eq!(delivery.incident_id, Some(incident.id));
    assert_eq!(delivery.notification_channel_id, Some(channel.id));

    let steps = run.steps().order_by(FlowRunStep::started_at.asc()).get().await?;
    let trace: Vec<(&str, StepStatus, Option<&str>)> = steps
        .iter()
        .map(|step| (step.node_id.as_str(), step.status, step.handle.as_deref()))
        .collect();
    assert_eq!(
        trace,
        [
            ("trigger", StepStatus::Succeeded, Some("next")),
            ("notify", StepStatus::Succeeded, Some("next")),
        ]
    );
    assert_eq!(steps[1].output, Some(json!({ "sent_to": [channel.name] })));

    Ok(())
}

#[laravel::test]
async fn a_flow_runs_once_per_incident(_app: Application) -> laravel::Result<()> {
    let flow = flow(down_then_notify().into_graph()).await?;
    let version_id = flow.published_version_id.expect("a published flow");
    let (monitor, incident, event) = outage("API").await?;
    let again = events::store(EventType::MonitorDown, &monitor, Some(&incident)).await?;

    assert!(matching::open_run(&event, flow.id, version_id).await?.is_some());
    assert!(matching::open_run(&again, flow.id, version_id).await?.is_none());
    assert_eq!(FlowRun::query().count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn a_delay_holds_the_alert_back(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let mut chain = Chain::default();
    chain.add("trigger", NodeKind::MonitorDown, None);
    chain.add("delay", NodeKind::Delay, config(r#"{ "seconds": 300 }"#));
    chain.add("notify", NodeKind::Notify, config(MONITOR_CHANNELS));
    let flow = flow(chain.into_graph()).await?;
    NotificationChannel::factory().create().await?;
    let (_, _, event) = outage("API").await?;

    let (run, workflow) = start(&app, &flow, &event).await?;

    workflow.assert_sleeping();
    queue.assert_nothing_pushed();
    let waiting = FlowRun::find_or_fail(run.id).await?;
    assert_eq!(waiting.status, RunStatus::Waiting);
    assert_eq!(waiting.waiting_for.as_deref(), Some("delay"));

    app.travel(5.minutes());
    workflow.advance().await.assert_completed();

    queue.assert_pushed_times::<SendAlert>(1);
    assert_eq!(status(&run).await?, RunStatus::Completed);

    Ok(())
}

#[laravel::test]
async fn a_monitor_that_recovers_during_the_delay_alerts_nobody(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let mut chain = Chain::default();
    chain.add("trigger", NodeKind::MonitorDown, None);
    chain.add("delay", NodeKind::Delay, config(r#"{ "seconds": 300 }"#));
    chain.add("notify", NodeKind::Notify, config(MONITOR_CHANNELS));
    let flow = flow(chain.into_graph()).await?;
    NotificationChannel::factory().create().await?;
    let (mut monitor, mut incident, event) = outage("API").await?;

    let (run, _workflow) = start(&app, &flow, &event).await?;
    resolve(&mut monitor, &mut incident).await?;
    matching::settle(incident.id).await?;

    let run = FlowRun::find_or_fail(run.id).await?;
    assert_eq!(run.status, RunStatus::Cancelled);
    assert_eq!(run.reason.as_deref(), Some("resolved"));
    assert!(run.waiting_for.is_none());

    let delay = run
        .steps()
        .filter(FlowRunStep::node_id.eq("delay"))
        .first_or_fail()
        .await?;
    assert_eq!(delay.status, StepStatus::Skipped);
    queue.assert_nothing_pushed();

    Ok(())
}

fn alert_wait_and_follow_up() -> Chain {
    let mut chain = Chain::default();
    chain.add("trigger", NodeKind::MonitorDown, None);
    chain.add("notify", NodeKind::Notify, config(MONITOR_CHANNELS));
    chain.add(
        "wait",
        NodeKind::WaitForResolve,
        config(r#"{ "timeout_seconds": 900 }"#),
    );
    chain.branch("resolved");
    chain.add("recovered", NodeKind::NotifyAlerted, None);

    chain
}

#[laravel::test]
async fn a_wait_that_sees_the_resolve_tells_the_channels_that_were_alerted(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let flow = flow(alert_wait_and_follow_up().into_graph()).await?;
    let alerted = NotificationChannel::factory().create().await?;
    let (mut monitor, mut incident, event) = outage("API").await?;

    let (run, workflow) = start(&app, &flow, &event).await?;
    workflow.assert_waiting_for(runtime::token(run.id, "wait"));

    // A channel added during the outage never heard of it, so it is not told of the recovery either.
    let later = NotificationChannel::factory().create().await?;
    app.travel(3.minutes());
    resolve(&mut monitor, &mut incident).await?;
    matching::settle(incident.id).await?;

    assert_eq!(status(&run).await?, RunStatus::Completed);
    queue.assert_pushed_times::<SendAlert>(2);
    queue.assert_pushed_where::<SendAlert>(|job| {
        job.channel_id == alerted.id && job.alert.event == "monitor.up" && job.alert.body == "Recovered after 3m."
    });
    queue.assert_not_pushed_where::<SendAlert>(|job| job.channel_id == later.id);

    let recovery = AlertDelivery::query()
        .filter(AlertDelivery::node_id.eq("recovered"))
        .first_or_fail()
        .await?;
    assert_eq!(recovery.kind, DeliveryKind::Recovery);

    let wait = FlowRunStep::query()
        .filter(FlowRunStep::node_id.eq("wait"))
        .first_or_fail()
        .await?;
    assert_eq!(wait.handle.as_deref(), Some("resolved"));

    Ok(())
}

#[laravel::test]
async fn a_wait_that_times_out_escalates(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let on_call = NotificationChannel::factory().create().await?;
    let mut chain = alert_wait_and_follow_up();
    chain.back_to("wait", "timeout");
    chain.add(
        "escalate",
        NodeKind::Notify,
        Some(json!({ "targets": { "kind": "channels", "channel_ids": [on_call.id] }, "message": null })),
    );
    let flow = flow(chain.into_graph()).await?;
    let (mut monitor, _, event) = outage("API").await?;
    update!(monitor {
        alert_all_channels: false
    })
    .await?;

    let (run, workflow) = start(&app, &flow, &event).await?;
    queue.assert_nothing_pushed();

    app.travel(15.minutes());
    workflow.advance().await.assert_completed();

    queue.assert_pushed_times::<SendAlert>(1);
    queue.assert_pushed_where::<SendAlert>(|job| job.channel_id == on_call.id && job.alert.event == "monitor.down");
    assert_eq!(
        AlertDelivery::query().first_or_fail().await?.kind,
        DeliveryKind::Escalation
    );
    assert_eq!(status(&run).await?, RunStatus::Completed);

    Ok(())
}

fn alert_and_remind(remind: &str) -> Chain {
    let mut chain = down_then_notify();
    chain.add("remind", NodeKind::Remind, config(remind));

    chain
}

#[laravel::test]
async fn reminders_repeat_until_their_limit(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let flow = flow(
        alert_and_remind(
            r#"{ "targets": { "kind": "monitor_channels" }, "interval_seconds": 600, "max_times": 2, "message": null }"#,
        )
        .into_graph(),
    )
    .await?;
    NotificationChannel::factory().create().await?;
    let (_, _, event) = outage("API").await?;

    let (run, workflow) = start(&app, &flow, &event).await?;
    queue.assert_pushed_times::<SendAlert>(1);

    app.travel(9.minutes());
    workflow.advance().await;
    queue.assert_pushed_times::<SendAlert>(1);

    app.travel(1.minutes());
    workflow.advance().await;
    queue.assert_pushed_times::<SendAlert>(2);
    queue.assert_pushed_where::<SendAlert>(|job| {
        job.alert.event == "monitor.still_down"
            && job.alert.title == "API is still down"
            && job.alert.body == "Down for 10m. Unexpected status 503"
    });

    app.travel(10.minutes());
    workflow.advance().await.assert_completed();
    queue.assert_pushed_times::<SendAlert>(3);

    let remind = FlowRunStep::query()
        .filter(FlowRunStep::node_id.eq("remind") & FlowRunStep::handle.eq("done"))
        .first_or_fail()
        .await?;
    assert_eq!(remind.output, Some(json!({ "times": 2 })));
    assert_eq!(
        AlertDelivery::query()
            .filter(AlertDelivery::kind.eq(DeliveryKind::Reminder))
            .count()
            .await?,
        2
    );
    assert_eq!(status(&run).await?, RunStatus::Completed);

    Ok(())
}

const OWN_INTERVAL: &str =
    r#"{ "targets": { "kind": "monitor_channels" }, "interval_seconds": null, "max_times": null, "message": null }"#;

#[laravel::test]
async fn reminders_can_follow_the_monitors_own_interval(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let flow = flow(alert_and_remind(OWN_INTERVAL).into_graph()).await?;
    NotificationChannel::factory().create().await?;
    let (mut monitor, _, event) = outage("API").await?;
    update!(monitor {
        reminder_minutes: Some(30)
    })
    .await?;
    let (_, _, unreminded) = outage("Worker").await?;

    let (_, workflow) = start(&app, &flow, &event).await?;
    let (quiet, quiet_workflow) = start(&app, &flow, &unreminded).await?;

    quiet_workflow.assert_completed();
    assert_eq!(status(&quiet).await?, RunStatus::Completed);
    queue.assert_pushed_times::<SendAlert>(2);

    app.travel(30.minutes());
    workflow.advance().await;
    queue.assert_pushed_times::<SendAlert>(3);

    // The period counts from the reminder, and a paused monitor is left alone.
    update!(monitor { paused: true }).await?;
    app.travel(30.minutes());
    workflow.advance().await;
    queue.assert_pushed_times::<SendAlert>(3);

    Ok(())
}

#[laravel::test]
async fn a_resolve_stops_a_run_that_is_reminding(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let flow = flow(alert_and_remind(OWN_INTERVAL).into_graph()).await?;
    NotificationChannel::factory().create().await?;
    let (mut monitor, mut incident, event) = outage("API").await?;
    update!(monitor {
        reminder_minutes: Some(30)
    })
    .await?;

    let (run, workflow) = start(&app, &flow, &event).await?;
    resolve(&mut monitor, &mut incident).await?;
    matching::settle(incident.id).await?;

    let run = FlowRun::find_or_fail(run.id).await?;
    assert_eq!(run.status, RunStatus::Cancelled);
    assert_eq!(run.reason.as_deref(), Some("resolved"));

    app.travel(30.minutes());
    workflow.advance().await;
    queue.assert_pushed_times::<SendAlert>(1);

    Ok(())
}

#[laravel::test]
async fn a_flow_that_does_not_stop_on_resolve_ends_its_reminders_and_carries_on(
    app: Application,
) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let mut chain = alert_and_remind(
        r#"{ "targets": { "kind": "monitor_channels" }, "interval_seconds": 600, "max_times": null, "message": null }"#,
    );
    chain.add(
        "wait",
        NodeKind::WaitForResolve,
        config(r#"{ "timeout_seconds": 86400 }"#),
    );
    chain.branch("resolved");
    chain.add("recovered", NodeKind::NotifyAlerted, None);
    let flow = flow(chain.into_graph()).await?;
    let mut version = flows::published(&flow).await?.expect("a published version");
    update!(version { stop_on_resolve: false }).await?;
    NotificationChannel::factory().create().await?;
    let (mut monitor, mut incident, event) = outage("API").await?;

    let (run, _workflow) = start(&app, &flow, &event).await?;
    app.travel(2.minutes());
    resolve(&mut monitor, &mut incident).await?;
    matching::settle(incident.id).await?;

    assert_eq!(status(&run).await?, RunStatus::Completed);
    queue.assert_pushed_times::<SendAlert>(2);
    queue.assert_pushed_where::<SendAlert>(|job| job.alert.event == "monitor.up");
    queue.assert_not_pushed_where::<SendAlert>(|job| job.alert.event == "monitor.still_down");

    Ok(())
}

#[laravel::test]
async fn a_condition_picks_the_branch(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let critical = Tag::factory().create().await?;
    let (pager, chat) = (
        NotificationChannel::factory().create().await?,
        NotificationChannel::factory().create().await?,
    );
    let to = |channel: &NotificationChannel| {
        Some(json!({ "targets": { "kind": "channels", "channel_ids": [channel.id] }, "message": null }))
    };

    let mut chain = Chain::default();
    chain.add("trigger", NodeKind::MonitorDown, None);
    chain.add(
        "condition",
        NodeKind::Condition,
        Some(json!({ "match": "all", "rules": [{ "field": "tag", "operator": "in", "value": [critical.id] }] })),
    );
    chain.add("page", NodeKind::Notify, to(&pager));
    chain.back_to("condition", "false");
    chain.add("chat", NodeKind::Notify, to(&chat));
    let flow = flow(chain.into_graph()).await?;

    let (tagged, _, tagged_event) = outage("API").await?;
    tagged.tags().attach(&critical).await?;
    let (_, _, plain_event) = outage("Blog").await?;

    start(&app, &flow, &tagged_event).await?.1.assert_completed();
    start(&app, &flow, &plain_event).await?.1.assert_completed();

    queue.assert_pushed_times::<SendAlert>(2);
    queue.assert_pushed_where::<SendAlert>(|job| job.channel_id == pager.id && job.alert.title == "API is down");
    queue.assert_pushed_where::<SendAlert>(|job| job.channel_id == chat.id && job.alert.title == "Blog is down");

    Ok(())
}

fn notify_a_channel_that_is_gone() -> Chain {
    let mut chain = Chain::default();
    chain.add("trigger", NodeKind::MonitorDown, None);
    chain.add(
        "notify",
        NodeKind::Notify,
        Some(json!({ "targets": { "kind": "channels", "channel_ids": [laravel::str::uuid7()] }, "message": null })),
    );

    chain
}

/// Publishing refuses a graph that points at a missing channel, so the channel has to go missing afterwards.
async fn flow_whose_channel_was_deleted(chain: Chain) -> laravel::Result<Flow> {
    let channel = NotificationChannel::factory().create().await?;
    let mut graph = chain.into_graph();
    for node in graph.nodes.iter_mut().filter(|node| node.id == "notify") {
        node.config = json!({ "targets": { "kind": "channels", "channel_ids": [channel.id] }, "message": null });
    }

    let flow = flow(graph).await?;
    channel.delete().await?;

    Ok(flow)
}

#[laravel::test]
async fn a_run_that_fails_before_alerting_anyone_tells_the_admins(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let admin = User::factory().create().await?;
    User::factory().viewer().create().await?;
    let flow = flow_whose_channel_was_deleted(notify_a_channel_that_is_gone()).await?;
    let (_, _, event) = outage("API").await?;

    let (run, workflow) = start(&app, &flow, &event).await?;

    workflow.assert_completed();
    let run = FlowRun::find_or_fail(run.id).await?;
    assert_eq!(run.status, RunStatus::Failed);
    assert!(run.error.as_deref().is_some_and(|error| error.contains("channels")));

    mail.assert_queued_times::<AlertingFailed>(1);
    mail.assert_queued_where::<AlertingFailed>(|sent| {
        sent.has_to(&admin.email) && sent.subject() == "Nobody was alerted that API is down"
    });

    Ok(())
}

#[laravel::test]
async fn a_failing_node_takes_its_failed_handle_when_that_leads_on(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let mail = mail::fake();
    let mut chain = notify_a_channel_that_is_gone();
    chain.branch("failed");
    chain.add("fallback", NodeKind::Notify, config(MONITOR_CHANNELS));
    let flow = flow_whose_channel_was_deleted(chain).await?;
    let fallback = NotificationChannel::factory().create().await?;
    let (_, _, event) = outage("API").await?;

    let (run, workflow) = start(&app, &flow, &event).await?;

    workflow.assert_completed();
    assert_eq!(status(&run).await?, RunStatus::Completed);
    queue.assert_pushed_where::<SendAlert>(|job| job.channel_id == fallback.id);
    mail.assert_queued_times::<AlertingFailed>(0);

    let failed = FlowRunStep::query()
        .filter(FlowRunStep::node_id.eq("notify"))
        .first_or_fail()
        .await?;
    assert_eq!(failed.status, StepStatus::Failed);
    assert_eq!(failed.handle.as_deref(), Some("failed"));

    Ok(())
}

#[laravel::test]
async fn a_message_override_fills_in_the_events_variables(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let mut chain = Chain::default();
    chain.add("trigger", NodeKind::MonitorDown, None);
    chain.add(
        "notify",
        NodeKind::Notify,
        Some(json!({
            "targets": { "kind": "monitor_channels" },
            "message": { "title": "{{ monitor.name }} needs you", "body": null },
        })),
    );
    let flow = flow(chain.into_graph()).await?;
    NotificationChannel::factory().create().await?;
    let (_, _, event) = outage("API").await?;

    start(&app, &flow, &event).await?;

    queue.assert_pushed_where::<SendAlert>(|job| {
        job.alert.title == "API needs you" && job.alert.body == "Unexpected status 503"
    });

    Ok(())
}

#[laravel::test]
async fn a_test_run_sends_nothing_and_does_not_wait(_app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let flow = flow(alert_wait_and_follow_up().into_graph()).await?;
    let channel = NotificationChannel::factory().create().await?;
    let (_, _, event) = outage("API").await?;
    let version = flows::published(&flow).await?.expect("a published version");

    let timed_out = runtime::test(&flow, &version, &event, &HashMap::new()).await?;
    let resolved = runtime::test(
        &flow,
        &version,
        &event,
        &HashMap::from([("wait".to_owned(), "resolved".to_owned())]),
    )
    .await?;

    queue.assert_nothing_pushed();
    assert_eq!(AlertDelivery::query().count().await?, 0);
    assert_eq!(
        (timed_out.mode, timed_out.status),
        (RunMode::Test, RunStatus::Completed)
    );

    let handles = async |run: &FlowRun| -> laravel::Result<Vec<(String, Option<String>)>> {
        let steps = run.steps().order_by(FlowRunStep::started_at.asc()).get().await?;

        Ok(steps.into_iter().map(|step| (step.node_id, step.handle)).collect())
    };
    assert_eq!(
        handles(&timed_out).await?.last(),
        Some(&("wait".to_owned(), Some("timeout".to_owned())))
    );
    assert_eq!(
        handles(&resolved).await?.last(),
        Some(&("recovered".to_owned(), Some("next".to_owned())))
    );

    let notify = resolved
        .steps()
        .filter(FlowRunStep::node_id.eq("notify"))
        .first_or_fail()
        .await?;
    assert_eq!(notify.output, Some(json!({ "would_send_to": [channel.name] })));
    let recovered = resolved
        .steps()
        .filter(FlowRunStep::node_id.eq("recovered"))
        .first_or_fail()
        .await?;
    assert_eq!(recovered.output, Some(json!({ "would_send_to": [channel.name] })));

    Ok(())
}

#[laravel::test]
async fn a_resumed_signal_reaches_a_wait_that_is_not_there_yet(app: Application) -> laravel::Result<()> {
    let flow = flow(alert_wait_and_follow_up().into_graph()).await?;
    let (_, _, event) = outage("API").await?;

    let (run, workflow) = start(&app, &flow, &event).await?;

    workflow
        .resume(runtime::token(run.id, "wait"), Signal::Resolved)
        .await
        .assert_completed();
    assert_eq!(status(&run).await?, RunStatus::Completed);

    Ok(())
}

#[laravel::test]
async fn a_branch_beside_a_wait_is_not_past_the_resolve_the_wait_saw(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let mut chain = alert_wait_and_follow_up();
    chain.back_to("notify", "next");
    chain.add(
        "remind",
        NodeKind::Remind,
        config(
            r#"{ "targets": { "kind": "monitor_channels" }, "interval_seconds": 600, "max_times": null, "message": null }"#,
        ),
    );
    let flow = flow(chain.into_graph()).await?;
    NotificationChannel::factory().create().await?;
    let (mut monitor, mut incident, event) = outage("API").await?;

    let (run, workflow) = start(&app, &flow, &event).await?;
    resolve(&mut monitor, &mut incident).await?;
    matching::settle(incident.id).await?;

    // The wait's own branch tells of the recovery; the reminders drawn below it have nothing left to say.
    let run = FlowRun::find_or_fail(run.id).await?;
    assert_eq!(run.status, RunStatus::Cancelled);
    assert_eq!(run.reason.as_deref(), Some("resolved"));

    app.travel(10.minutes());
    workflow.advance().await;
    queue.assert_pushed_times::<SendAlert>(2);
    queue.assert_pushed_where::<SendAlert>(|job| job.alert.event == "monitor.up");
    queue.assert_not_pushed_where::<SendAlert>(|job| job.alert.event == "monitor.still_down");

    Ok(())
}

#[laravel::test]
async fn nodes_may_be_called_what_the_run_calls_its_own_steps(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let mut chain = Chain::default();
    chain.add("load", NodeKind::MonitorDown, None);
    chain.add("finish", NodeKind::Notify, config(MONITOR_CHANNELS));
    let flow = flow(chain.into_graph()).await?;
    NotificationChannel::factory().create().await?;
    let (_, _, event) = outage("API").await?;

    let (run, workflow) = start(&app, &flow, &event).await?;

    workflow.assert_completed();
    let run = FlowRun::find_or_fail(run.id).await?;
    assert_eq!(run.error, None);
    assert_eq!(run.status, RunStatus::Completed);
    queue.assert_pushed_times::<SendAlert>(1);

    Ok(())
}

#[laravel::test]
async fn a_notify_after_the_resolve_says_the_monitor_is_up_again(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let mut chain = Chain::default();
    chain.add("trigger", NodeKind::MonitorDown, None);
    chain.add(
        "wait",
        NodeKind::WaitForResolve,
        config(r#"{ "timeout_seconds": 900 }"#),
    );
    chain.branch("resolved");
    chain.add("notify", NodeKind::Notify, config(MONITOR_CHANNELS));
    let flow = flow(chain.into_graph()).await?;
    NotificationChannel::factory().create().await?;
    let (mut monitor, mut incident, event) = outage("API").await?;

    let (run, _workflow) = start(&app, &flow, &event).await?;
    app.travel(3.minutes());
    resolve(&mut monitor, &mut incident).await?;
    matching::settle(incident.id).await?;

    assert_eq!(status(&run).await?, RunStatus::Completed);
    queue.assert_pushed_times::<SendAlert>(1);
    queue.assert_pushed_where::<SendAlert>(|job| {
        job.alert.event == "monitor.up"
            && job.alert.title == "API is up again"
            && job.alert.body == "Recovered after 3m."
    });
    assert_eq!(
        AlertDelivery::query().first_or_fail().await?.kind,
        DeliveryKind::Recovery
    );

    Ok(())
}

#[laravel::test]
async fn an_escalation_waits_for_a_pause_or_maintenance_to_end_and_goes_out_then(
    app: Application,
) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let mut chain = alert_wait_and_follow_up();
    chain.back_to("wait", "timeout");
    chain.add("escalate", NodeKind::Notify, config(MONITOR_CHANNELS));
    let flow = flow(chain.into_graph()).await?;
    NotificationChannel::factory().create().await?;
    let escalation = async |run: &FlowRun| {
        FlowRunStep::query()
            .filter(FlowRunStep::flow_run_id.eq(run.id) & FlowRunStep::node_id.eq("escalate"))
            .first_or_fail()
            .await
    };

    let (mut paused, _, event) = outage("API").await?;
    let (first, first_workflow) = start(&app, &flow, &event).await?;
    update!(paused { paused: true }).await?;

    let (maintained, _, event) = outage("Shop").await?;
    let (second, second_workflow) = start(&app, &flow, &event).await?;
    let window = create!(MaintenanceWindow::factory() {
        starts_at: laravel::now(),
        ends_at: laravel::now().plus(1.hour()),
    })
    .await?;
    window.monitors().sync(&[maintained.id]).await?;
    queue.assert_pushed_times::<SendAlert>(2);

    app.travel(15.minutes());
    first_workflow.advance().await;
    second_workflow.advance().await;

    queue.assert_pushed_times::<SendAlert>(2);
    assert_eq!(status(&first).await?, RunStatus::Waiting);
    let waiting = escalation(&first).await?;
    assert_eq!(waiting.status, StepStatus::Waiting);
    assert_eq!(
        waiting.output,
        Some(json!({ "postponed_until": null, "reason": "paused" }))
    );
    assert_eq!(
        escalation(&second).await?.output,
        Some(json!({ "postponed_until": window.ends_at, "reason": "maintenance" }))
    );

    // A pause has no end to wait for, so the run looks again every five minutes.
    app.travel(5.minutes());
    first_workflow.advance().await;
    queue.assert_pushed_times::<SendAlert>(2);

    update!(paused { paused: false }).await?;
    app.travel(5.minutes());
    first_workflow.advance().await.assert_completed();
    queue.assert_pushed_times::<SendAlert>(3);

    let sent = escalation(&first).await?;
    assert_eq!(sent.status, StepStatus::Succeeded);
    assert!(sent.output.is_some_and(
        |output| output["sent_to"].as_array().map(Vec::len) == Some(1) && output["postponed_until"].is_string()
    ));

    // The window is over an hour after it began, which is when the other run looks again.
    second_workflow.advance().await;
    queue.assert_pushed_times::<SendAlert>(3);
    app.travel(35.minutes());
    second_workflow.advance().await.assert_completed();
    queue.assert_pushed_times::<SendAlert>(4);
    assert_eq!(
        AlertDelivery::query()
            .filter(AlertDelivery::kind.eq(DeliveryKind::Escalation))
            .count()
            .await?,
        2
    );

    Ok(())
}

#[laravel::test]
async fn a_postponed_escalation_lapses_when_the_incident_resolves_meanwhile(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let mut chain = alert_wait_and_follow_up();
    chain.back_to("wait", "timeout");
    chain.add("escalate", NodeKind::Notify, config(MONITOR_CHANNELS));
    let flow = flow(chain.into_graph()).await?;
    NotificationChannel::factory().create().await?;
    let (mut monitor, mut incident, event) = outage("API").await?;
    let (run, workflow) = start(&app, &flow, &event).await?;
    update!(monitor { paused: true }).await?;

    app.travel(15.minutes());
    workflow.advance().await;
    assert_eq!(status(&run).await?, RunStatus::Waiting);

    update!(monitor { paused: false }).await?;
    resolve(&mut monitor, &mut incident).await?;
    matching::settle(incident.id).await?;

    let run = FlowRun::find_or_fail(run.id).await?;
    assert_eq!(run.status, RunStatus::Cancelled);
    assert_eq!(run.reason.as_deref(), Some("resolved"));

    app.travel(5.minutes());
    workflow.advance().await;
    queue.assert_pushed_times::<SendAlert>(1);

    Ok(())
}

#[laravel::test]
async fn reminders_that_kept_quiet_for_a_pause_do_not_use_up_the_ones_asked_for(
    app: Application,
) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let flow = flow(
        alert_and_remind(
            r#"{ "targets": { "kind": "monitor_channels" }, "interval_seconds": 600, "max_times": 2, "message": null }"#,
        )
        .into_graph(),
    )
    .await?;
    NotificationChannel::factory().create().await?;
    let (mut monitor, _, event) = outage("API").await?;
    let (run, workflow) = start(&app, &flow, &event).await?;

    update!(monitor { paused: true }).await?;
    for _ in 0..3 {
        app.travel(10.minutes());
        workflow.advance().await;
    }
    queue.assert_pushed_times::<SendAlert>(1);
    assert_eq!(status(&run).await?, RunStatus::Waiting);

    update!(monitor { paused: false }).await?;
    for _ in 0..2 {
        app.travel(10.minutes());
        workflow.advance().await;
    }

    queue.assert_pushed_times::<SendAlert>(3);
    assert_eq!(status(&run).await?, RunStatus::Completed);
    let remind = FlowRunStep::query()
        .filter(FlowRunStep::node_id.eq("remind") & FlowRunStep::handle.eq("done"))
        .first_or_fail()
        .await?;
    assert_eq!(remind.output, Some(json!({ "times": 2 })));

    Ok(())
}

#[laravel::test]
async fn a_failing_run_is_no_news_when_another_flow_alerted_and_two_are_one_warning(
    app: Application,
) -> laravel::Result<()> {
    let _queue = queue::fake().only::<SendAlert>();
    let mail = mail::fake();
    User::factory().create().await?;
    let failing = flow_whose_channel_was_deleted(notify_a_channel_that_is_gone()).await?;
    let mut alerting = flows::create(NewFlow {
        name: "Alerts".into(),
        graph: down_then_notify().into_graph(),
        origin: FlowOrigin::Custom,
        template_key: None,
        created_by: None,
    })
    .await?;
    assert!(flows::publish(&mut alerting, None).await?.is_ok());
    NotificationChannel::factory().create().await?;

    let (_, _, event) = outage("API").await?;
    start(&app, &alerting, &event).await?;
    let (run, _) = start(&app, &failing, &event).await?;

    assert_eq!(status(&run).await?, RunStatus::Failed);
    mail.assert_queued_times::<AlertingFailed>(0);

    // Without the flow that alerts, both runs of an outage fail, and the admins hear of the outage once.
    flows::enable(&mut alerting, false, None).await?;
    let mut also_failing = flows::create(NewFlow {
        name: "Fails too".into(),
        graph: flows::published(&failing).await?.expect("a published version").graph,
        origin: FlowOrigin::Custom,
        template_key: None,
        created_by: None,
    })
    .await?;
    update!(also_failing {
        published_version_id: failing.published_version_id
    })
    .await?;
    let (_, _, event) = outage("Shop").await?;
    start(&app, &failing, &event).await?;
    let version_id = failing.published_version_id.expect("a published flow");
    let second = matching::open_run(&event, also_failing.id, version_id)
        .await?
        .expect("a new run");
    app.workflow(RunFlow { flow_run_id: second.id }).await;

    assert_eq!(status(&second).await?, RunStatus::Failed);
    mail.assert_queued_times::<AlertingFailed>(1);

    Ok(())
}

#[laravel::test]
async fn deleting_a_monitor_stops_the_runs_that_wait_on_it(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let flow = flow(alert_wait_and_follow_up().into_graph()).await?;
    NotificationChannel::factory().create().await?;
    let (monitor, _, event) = outage("API").await?;
    let (run, workflow) = start(&app, &flow, &event).await?;

    app::actions::monitors::delete(monitor).await?;

    let run = FlowRun::find_or_fail(run.id).await?;
    assert_eq!(run.status, RunStatus::Cancelled);
    assert_eq!(run.reason.as_deref(), Some("monitor_deleted"));
    assert!(run.waiting_for.is_none());

    app.travel(15.minutes());
    workflow.advance().await;
    queue.assert_pushed_times::<SendAlert>(1);

    Ok(())
}

#[laravel::test]
async fn a_run_stops_on_a_resolve_as_the_version_it_started_on_says(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendAlert>();
    let mut chain = down_then_notify();
    chain.add("delay", NodeKind::Delay, config(r#"{ "seconds": 300 }"#));
    chain.add("again", NodeKind::Notify, config(MONITOR_CHANNELS));
    let graph = chain.into_graph();
    let mut flow = flow(graph.clone()).await?;
    NotificationChannel::factory().create().await?;
    let (mut monitor, mut incident, event) = outage("API").await?;
    let (run, _workflow) = start(&app, &flow, &event).await?;

    // What is published while the run waits is for the runs that start after it.
    flows::save_draft(
        &mut flow,
        flows::DraftChanges {
            name: "Test flow".into(),
            description: None,
            stop_on_resolve: false,
            graph,
            max_alerts_per_run: None,
            max_runs_per_hour: None,
        },
        None,
    )
    .await?;
    assert!(flows::publish(&mut flow, None).await?.is_ok());

    resolve(&mut monitor, &mut incident).await?;
    matching::settle(incident.id).await?;

    let run = FlowRun::find_or_fail(run.id).await?;
    assert_eq!(run.status, RunStatus::Cancelled);
    assert_eq!(run.reason.as_deref(), Some("resolved"));
    queue.assert_pushed_times::<SendAlert>(1);

    Ok(())
}
