use std::collections::HashSet;

use laravel::db::{self, values};
use laravel::model::create;
use laravel::str::Uuid;
use laravel::workflow;

use crate::actions::{page_outages, services};
use crate::automations::catalog::NodeKind;
use crate::automations::events::{self, EventType, Payload};
use crate::automations::graph::Graph;
use crate::automations::limits::Limits;
use crate::automations::runtime::{self, Signal};
use crate::automations::subject::Subject;
use crate::automations::{limits, notices, reach, scope};
use crate::models::{
    AlertDelivery, DeliveryKind, DeliveryStatus, Flow, FlowRun, FlowTrigger, FlowVersion, HoldReason, Incident,
    Monitor, RecordedEvent, RunMode, RunStatus, Service, Tag,
};
use crate::workflows::RunFlow;

/// Starts a run of every enabled flow whose trigger listens for the event on its subject. A flow runs
/// once per incident, or once per event when there is no incident, however often this is called. For a service every
/// event counts: its incident reopens when it soon goes down again, and that has to be told again.
pub async fn match_flows(event: &RecordedEvent) -> laravel::Result<()> {
    let Some(event_type) = EventType::named(&event.kind) else {
        return Ok(());
    };

    if let (EventType::MonitorUp, Some(incident_id)) = (event_type, event.incident_id) {
        settle(incident_id).await?;
    }

    if event_type.is_about_service() {
        settle_earlier(event).await?;
    }

    // Services also go back up from being degraded or at risk. Only the flows that warned of that have something to
    // say then, and they wait for it themselves...
    if event_type == EventType::ServiceUp && event.incident_id.is_none() {
        return Ok(());
    }

    let Some(subject) = Subject::of(event).await? else {
        return Ok(());
    };

    let mut triggers = match &subject {
        Subject::Monitor(monitor) => triggers_for(event_type, monitor).await?,
        Subject::Service(service) => triggers_for_service(event_type, service, event).await?,
    };
    // A flow that only emails subscribers does not alert the team, so it never makes an outage one that was heard of...
    let alerting = that_alert_the_team(&triggers).await?;
    let alerts_team = |trigger: &FlowTrigger| alerting.contains(&trigger.flow_version_id);

    // ...and while no status page emails outages, it would only fill the list of runs.
    if !triggers.iter().all(alerts_team) && page_outages::automatic_pages().await?.is_empty() {
        triggers.retain(alerts_team);
    }

    // A monitor that recovered before this ran needs no warning that nobody heard of the outage...
    if !triggers.iter().any(alerts_team) && event_type == EventType::MonitorDown && subject.is_down() {
        notices::nobody_alerted(event, "no enabled automation covers this monitor.").await;
    }

    let mut seen: Vec<Uuid> = Vec::new();
    let mut started = 0;
    let mut turned_away = Vec::new();

    for trigger in &triggers {
        if seen.contains(&trigger.flow_id) {
            continue;
        }
        seen.push(trigger.flow_id);

        match start(event, trigger, &subject).await? {
            _ if !alerts_team(trigger) => {}
            Some(run) => turned_away.push(run),
            None => started += 1,
        }
    }

    // Flows that were all at their limit alert nobody either. They stay at it for a while, so only
    // the first run each turns away in an hour is worth a warning...
    if started == 0 && event_type == EventType::MonitorDown && subject.is_down() {
        for run in &turned_away {
            if limits::is_first_turned_away(run).await? {
                notices::nobody_alerted(
                    event,
                    "the automation that covers it had started as many runs as it may within an hour. \
                     Its channels hear of this outage, and of others until it may run again, in a summary later on.",
                )
                .await;
                break;
            }
        }
    }

    Ok(())
}

/// The triggers for this event whose scope takes the monitor in: all monitors, the monitor itself,
/// its group, its environment, one of its tags or the service it plays a role in.
async fn triggers_for(event: EventType, monitor: &Monitor) -> laravel::Result<Vec<FlowTrigger>> {
    let tags: Vec<Uuid> = monitor.tags().query().pluck(Tag::id).await?;
    let service = services::of_monitor(monitor.id).await?;
    let scoped = |kind: &'static str, id: Option<Uuid>| {
        id.map(|id| FlowTrigger::scope_kind.eq(kind) & FlowTrigger::scope_id.eq(id))
    };

    let scopes: Vec<db::Condition> = [
        Some(FlowTrigger::scope_kind.eq("all")),
        scoped("monitor", Some(monitor.id)),
        scoped("group", monitor.group_id),
        scoped("environment", monitor.environment_id),
        scoped("service", service),
        (!tags.is_empty()).then(|| FlowTrigger::scope_kind.eq("tag") & FlowTrigger::scope_id.is_in(tags)),
    ]
    .into_iter()
    .flatten()
    .collect();

    listening(event, scopes).await
}

/// The same, without the flows that tell only visitors.
pub async fn alerting_triggers_for(event: EventType, monitor: &Monitor) -> laravel::Result<Vec<FlowTrigger>> {
    let mut triggers = triggers_for(event, monitor).await?;
    let alerting = that_alert_the_team(&triggers).await?;
    triggers.retain(|trigger| alerting.contains(&trigger.flow_version_id));

    Ok(triggers)
}

/// The ids of the flow versions among these from which the team hears something.
async fn that_alert_the_team(triggers: &[FlowTrigger]) -> laravel::Result<Vec<Uuid>> {
    let ids: Vec<Uuid> = triggers.iter().map(|trigger| trigger.flow_version_id).collect();

    Ok(FlowVersion::find_many(ids)
        .await?
        .into_iter()
        .filter(|version| version.graph.alerts_team())
        .map(|version| version.id)
        .collect())
}

/// The triggers whose scope takes in the service, or one that suffers from it: whoever watches the webshop wants to
/// hear that the database took it down, and that is only told at the database. Unless the webshop is muted.
async fn triggers_for_service(
    event_type: EventType,
    service: &Service,
    event: &RecordedEvent,
) -> laravel::Result<Vec<FlowTrigger>> {
    let affected = Payload::of(event)
        .service
        .map(|service| service.affected)
        .unwrap_or_default();
    let affected: Vec<Uuid> = affected.iter().map(|service| service.id).collect();
    let listened_to = Service::query()
        .filter(Service::id.eq(service.id) | (Service::id.is_in(affected) & Service::muted_at.is_null()))
        .get()
        .await?;
    let ids: Vec<Uuid> = listened_to.iter().map(|service| service.id).collect();
    let groups: Vec<Uuid> = listened_to.iter().filter_map(|service| service.group_id).collect();
    let scopes = vec![
        FlowTrigger::scope_kind.eq("all"),
        FlowTrigger::scope_kind.eq("service") & FlowTrigger::scope_id.is_in(ids),
        FlowTrigger::scope_kind.eq("group") & FlowTrigger::scope_id.is_in(groups),
    ];

    listening(event_type, scopes).await
}

async fn listening(event: EventType, scopes: Vec<db::Condition>) -> laravel::Result<Vec<FlowTrigger>> {
    scope::triggers()
        .filter(FlowTrigger::event_type.eq(event.name()))
        .filter(db::any(scopes))
        .order_by(FlowTrigger::id.asc())
        .get()
        .await
}

/// The monitors being watched whose outage no enabled flow would hear of: those `alerting_triggers_for` finds nothing
/// for, asked about all of them at once.
pub async fn silent_monitors() -> laravel::Result<Vec<Monitor>> {
    let mut triggers = scope::triggers()
        .filter(FlowTrigger::event_type.eq(EventType::MonitorDown.name()))
        .get()
        .await?;
    let alerting = that_alert_the_team(&triggers).await?;
    triggers.retain(|trigger| alerting.contains(&trigger.flow_version_id));

    if triggers.iter().any(|trigger| trigger.scope_kind == "all") {
        return Ok(Vec::new());
    }

    let scopes: HashSet<(&str, Uuid)> = triggers
        .iter()
        .filter_map(|trigger| Some((trigger.scope_kind.as_str(), trigger.scope_id?)))
        .collect();
    let services = services::by_monitor().await?;
    let mut monitors = Monitor::query()
        .with(Monitor::tags)
        .filter(Monitor::paused.eq(false))
        .order_by(Monitor::name.asc())
        .order_by(Monitor::id.asc())
        .get()
        .await?;

    monitors.retain(|monitor| {
        let is_heard = |kind: &'static str, id: Option<Uuid>| id.is_some_and(|id| scopes.contains(&(kind, id)));

        !(is_heard("monitor", Some(monitor.id))
            || is_heard("group", monitor.group_id)
            || is_heard("environment", monitor.environment_id)
            || is_heard("service", services.get(&monitor.id).map(|service| service.id))
            || monitor.tags.iter().any(|tag| is_heard("tag", Some(tag.id))))
    });

    Ok(monitors)
}

/// Starts the trigger's flow on the event. Returns the run that was recorded instead when the flow
/// has started as many runs as it may within an hour.
async fn start(event: &RecordedEvent, trigger: &FlowTrigger, subject: &Subject) -> laravel::Result<Option<FlowRun>> {
    let dedupe_key = dedupe_key(event, trigger.flow_id);
    let known = scope::runs()
        .filter(FlowRun::dedupe_key.eq(dedupe_key.as_str()))
        .exists()
        .await?;

    // A run that exists already was let through, or turned away, when it was first matched...
    if !known
        && let Some(flow) = Flow::find(trigger.flow_id).await?
        && limits::is_out_of_runs(&flow).await?
        && !ends_what_was_told(event).await?
    {
        return turn_away(event, trigger, subject, &dedupe_key).await;
    }

    let Some(run) = open_run(event, trigger.flow_id, trigger.flow_version_id).await? else {
        return Ok(None);
    };
    let Some(version) = FlowVersion::find(run.flow_version_id).await? else {
        return Ok(None);
    };

    let mut start = RunFlow { flow_run_id: run.id }
        .start()
        .unique(format!("flow_run:{}", run.id));

    for node in signalled_nodes(&version.graph) {
        start = start.claim(runtime::token(run.id, node));
    }

    start.await?;

    Ok(None)
}

/// Records that the event matched the flow and was not run, so the run shows up as what it is. The alerts it would have
/// sent are held like those over any other limit, so its channels hear of them in their summary.
async fn turn_away(
    event: &RecordedEvent,
    trigger: &FlowTrigger,
    subject: &Subject,
    dedupe_key: &str,
) -> laravel::Result<Option<FlowRun>> {
    // Together, as a retry of the job finds the run and leaves it at that...
    db::transaction(async |_| {
        let run = record_turned_away(event, trigger, dedupe_key).await?;

        if let Some(run) = &run {
            hold_alerts(event, run, subject).await?;
        }

        Ok(())
    })
    .await?;

    let run = scope::runs().filter(FlowRun::dedupe_key.eq(dedupe_key)).first().await?;

    Ok(run.filter(|run| run.event_id == event.id && run.reason.as_deref() == Some(limits::FLOW_LIMIT)))
}

/// The run, if this is the first time it is recorded.
async fn record_turned_away(
    event: &RecordedEvent,
    trigger: &FlowTrigger,
    dedupe_key: &str,
) -> laravel::Result<Option<FlowRun>> {
    let now = laravel::now();

    let inserted = db::table("flow_runs")
        .insert_or_ignore(values! {
            id: laravel::str::uuid7(),
            team_id: event.team_id,
            flow_id: trigger.flow_id,
            flow_version_id: trigger.flow_version_id,
            event_id: event.id,
            monitor_id: event.monitor_id,
            service_id: event.service_id(),
            incident_id: event.incident_id,
            dedupe_key: dedupe_key,
            mode: RunMode::Live,
            status: RunStatus::Cancelled,
            reason: limits::FLOW_LIMIT,
            started_at: now.clone(),
            finished_at: now,
        })
        .await?;

    if inserted == 0 {
        return Ok(None);
    }

    scope::runs().filter(FlowRun::dedupe_key.eq(dedupe_key)).first().await
}

async fn hold_alerts(event: &RecordedEvent, run: &FlowRun, subject: &Subject) -> laravel::Result<()> {
    let is_muted = matches!(subject, Subject::Service(service) if service.muted_at.is_some());
    if is_muted || is_over(event).await? {
        return Ok(());
    }
    let Some(version) = FlowVersion::find(run.flow_version_id).await? else {
        return Ok(());
    };
    let kind = match EventType::named(&event.kind) {
        Some(EventType::MonitorUp | EventType::ServiceUp | EventType::CertificateRenewed) => DeliveryKind::Recovery,
        _ => DeliveryKind::Alert,
    };
    let mut limits = Limits::outside_a_run().await?;

    for (node_id, channel) in reach::channels(&version.graph, subject).await? {
        let delivery = create!(AlertDelivery {
            team_id: run.team_id,
            flow_run_id: Some(run.id),
            node_id: Some(node_id),
            notification_channel_id: Some(channel.id),
            channel_name: channel.name.clone(),
            channel_kind: channel.kind,
            incident_id: run.incident_id,
            event: event.kind.clone(),
            kind,
            status: DeliveryStatus::Held,
            held_by: Some(HoldReason::FlowLimit),
            created_at: laravel::now(),
        })
        .await?;

        limits.held(&delivery, &channel).await?;
    }

    Ok(())
}

/// Whether the event is the end of an outage that somebody was alerted about, and so has to hear is over. There are never
/// more of these than alerts that the limits let through.
async fn ends_what_was_told(event: &RecordedEvent) -> laravel::Result<bool> {
    let is_the_end = matches!(
        EventType::named(&event.kind),
        Some(EventType::MonitorUp | EventType::ServiceUp)
    );
    let Some(incident_id) = event.incident_id.filter(|_| is_the_end) else {
        return Ok(false);
    };

    scope::deliveries()
        .filter(
            AlertDelivery::incident_id.eq(incident_id)
                & AlertDelivery::status.is_in(DeliveryStatus::OUT)
                & AlertDelivery::kind.is_in([DeliveryKind::Alert, DeliveryKind::Escalation, DeliveryKind::Reminder]),
        )
        .exists()
        .await
}

/// Whether the trouble the event is the start of ended before anyone could be told, which a run would not alert about.
async fn is_over(event: &RecordedEvent) -> laravel::Result<bool> {
    match EventType::named(&event.kind) {
        Some(kind) if kind.is_about_service() && kind.opens_trouble() => Ok(events::ended_at(event).await?.is_some()),
        Some(EventType::MonitorDown) => match event.incident_id {
            Some(id) => Ok(Incident::find(id)
                .await?
                .is_none_or(|incident| incident.resolved_at.is_some())),
            None => Ok(false),
        },
        _ => Ok(false),
    }
}

fn dedupe_key(event: &RecordedEvent, flow_id: Uuid) -> String {
    match event.incident_id.filter(|_| event.service_id().is_none()) {
        Some(incident_id) => format!("{flow_id}:{incident_id}"),
        None => format!("{flow_id}:{}", event.id),
    }
}

/// Writes the run of a flow for an event, unless the flow already ran for it.
/// Returns the run when its workflow is still to be started.
pub async fn open_run(event: &RecordedEvent, flow_id: Uuid, flow_version_id: Uuid) -> laravel::Result<Option<FlowRun>> {
    let dedupe_key = dedupe_key(event, flow_id);

    db::table("flow_runs")
        .insert_or_ignore(values! {
            id: laravel::str::uuid7(),
            team_id: event.team_id,
            flow_id: flow_id,
            flow_version_id: flow_version_id,
            event_id: event.id,
            monitor_id: event.monitor_id,
            service_id: event.service_id(),
            incident_id: event.incident_id,
            dedupe_key: dedupe_key.as_str(),
            mode: RunMode::Live,
            status: RunStatus::Running,
            started_at: laravel::now(),
        })
        .await?;

    // Reading the row back, instead of trusting the insert's count, lets a retry of the job start
    // the workflow of a run that an earlier try only got as far as inserting...
    let run = scope::runs().filter(FlowRun::dedupe_key.eq(dedupe_key)).first().await?;

    Ok(run.filter(|run| run.event_id == event.id && run.workflow_run_id.is_none() && run.is_live()))
}

/// The nodes that listen for a signal while they wait.
pub fn signalled_nodes(graph: &Graph) -> impl Iterator<Item = &str> {
    graph
        .nodes
        .iter()
        .filter(|node| matches!(node.kind(), Some(NodeKind::WaitForResolve | NodeKind::Remind)))
        .map(|node| node.id.as_str())
}

enum Settlement {
    Resume(String),
    Cancel(Option<workflow::RunId>),
    Leave,
}

/// Tells the live runs of an incident that it resolved. A run waiting in a node whose `resolved`
/// handle leads on continues there; otherwise it stops if its flow stops on resolve, and is woken
/// if not. A run in the middle of a step is left alone: its next step sees the incident itself.
pub async fn settle(incident_id: Uuid) -> laravel::Result<()> {
    let runs = scope::runs()
        .filter(
            FlowRun::incident_id.eq(incident_id)
                & FlowRun::mode.eq(RunMode::Live)
                & FlowRun::status.is_in([RunStatus::Running, RunStatus::Waiting]),
        )
        .pluck(FlowRun::id)
        .await?;

    settle_runs(runs).await
}

/// The same for what an event about a service puts an end to: whatever was the matter before it.
async fn settle_earlier(event: &RecordedEvent) -> laravel::Result<()> {
    let runs = scope::runs()
        .filter(
            FlowRun::service_id.eq(event.service_id())
                & FlowRun::mode.eq(RunMode::Live)
                & FlowRun::status.is_in([RunStatus::Running, RunStatus::Waiting]),
        )
        .get()
        .await?;
    let earlier = scope::events()
        .filter(RecordedEvent::id.is_in(runs.iter().map(|run| run.event_id).collect::<Vec<_>>()))
        .filter(RecordedEvent::occurred_at.lt(event.occurred_at))
        .pluck(RecordedEvent::id)
        .await?;

    settle_runs(
        runs.iter()
            .filter(|run| earlier.contains(&run.event_id))
            .map(|run| run.id)
            .collect(),
    )
    .await
}

async fn settle_runs(runs: Vec<Uuid>) -> laravel::Result<()> {
    for id in runs {
        let settlement = db::transaction(async |_| settle_run(id).await).await?;

        // Both wait for a transaction to commit before they reach the workflow, so they come after it.
        match settlement {
            Settlement::Resume(node) => {
                workflow::resume(runtime::token(id, &node), Signal::Resolved).await?;
            }
            Settlement::Cancel(Some(workflow_run_id)) => {
                workflow::cancel(workflow_run_id).reason("resolved").await?;
            }
            Settlement::Cancel(None) | Settlement::Leave => {}
        }
    }

    Ok(())
}

async fn settle_run(id: Uuid) -> laravel::Result<Settlement> {
    let run = scope::runs()
        .filter(FlowRun::id.eq(id))
        .lock_for_update()
        .first()
        .await?;
    let Some(mut run) = run.filter(|run| run.status == RunStatus::Waiting) else {
        return Ok(Settlement::Leave);
    };

    let (Some(_), Some(version)) = (
        Flow::find(run.flow_id).await?,
        FlowVersion::find(run.flow_version_id).await?,
    ) else {
        return Ok(Settlement::Leave);
    };

    let graph = &version.graph;
    let follows_outage = graph
        .trigger()
        .and_then(|(_, kind, _)| kind.event())
        .is_some_and(EventType::opens_trouble);
    let Some(node) = run
        .waiting_for
        .as_deref()
        .and_then(|id| graph.node(id))
        .filter(|_| follows_outage)
    else {
        return Ok(Settlement::Leave);
    };

    let kind = node.kind();
    let continues_on_resolve = kind == Some(NodeKind::WaitForResolve) && graph.is_connected(&node.id, "resolved");
    let hears_signals = matches!(kind, Some(NodeKind::WaitForResolve | NodeKind::Remind));

    if continues_on_resolve || (!version.stop_on_resolve && hears_signals) {
        return Ok(Settlement::Resume(node.id.clone()));
    }

    if !version.stop_on_resolve {
        return Ok(Settlement::Leave);
    }

    let workflow_run_id = run.workflow_run_id;
    runtime::end(&mut run, RunStatus::Cancelled, Some("resolved"), None).await?;

    Ok(Settlement::Cancel(workflow_run_id))
}
