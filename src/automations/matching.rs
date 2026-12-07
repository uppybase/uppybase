use laravel::db::{self, values};
use laravel::str::Uuid;
use laravel::workflow;

use crate::automations::catalog::NodeKind;
use crate::automations::events::EventType;
use crate::automations::graph::Graph;
use crate::automations::runtime::{self, Signal};
use crate::automations::{notices, scope};
use crate::models::{
    Flow, FlowRun, FlowTrigger, FlowVersion, Monitor, MonitorStatus, RecordedEvent, RunMode, RunStatus, Tag,
};
use crate::workflows::RunFlow;

/// Starts a run of every enabled flow whose trigger listens for the event on its monitor. A flow runs
/// once per incident, or once per event when there is no incident, however often this is called.
pub async fn match_flows(event: &RecordedEvent) -> laravel::Result<()> {
    let Some(event_type) = EventType::named(&event.kind) else {
        return Ok(());
    };

    if let (EventType::MonitorUp, Some(incident_id)) = (event_type, event.incident_id) {
        settle(incident_id).await?;
    }

    let monitor = match event.monitor_id {
        Some(id) => Monitor::find(id).await?,
        None => None,
    };
    let Some(monitor) = monitor else {
        return Ok(());
    };

    let triggers = triggers_for(event_type, &monitor).await?;

    // A monitor that recovered before this ran needs no warning that nobody heard of the outage...
    if triggers.is_empty() && event_type == EventType::MonitorDown && monitor.status == MonitorStatus::Down {
        notices::nobody_alerted(event, "no enabled automation covers this monitor.").await;
    }

    let mut started: Vec<Uuid> = Vec::new();
    for trigger in triggers {
        if !started.contains(&trigger.flow_id) {
            start(event, &trigger).await?;
            started.push(trigger.flow_id);
        }
    }

    Ok(())
}

/// The triggers for this event whose scope takes the monitor in: all monitors, the monitor itself,
/// its group, its environment or one of its tags.
pub async fn triggers_for(event: EventType, monitor: &Monitor) -> laravel::Result<Vec<FlowTrigger>> {
    let tags: Vec<Uuid> = monitor.tags().query().pluck(Tag::id).await?;
    let scoped = |kind: &'static str, id: Option<Uuid>| {
        id.map(|id| FlowTrigger::scope_kind.eq(kind) & FlowTrigger::scope_id.eq(id))
    };

    let scopes: Vec<db::Condition> = [
        Some(FlowTrigger::scope_kind.eq("all")),
        scoped("monitor", Some(monitor.id)),
        scoped("group", monitor.group_id),
        scoped("environment", monitor.environment_id),
        (!tags.is_empty()).then(|| FlowTrigger::scope_kind.eq("tag") & FlowTrigger::scope_id.is_in(tags)),
    ]
    .into_iter()
    .flatten()
    .collect();

    scope::triggers()
        .filter(FlowTrigger::event_type.eq(event.name()))
        .filter(db::any(scopes))
        .order_by(FlowTrigger::id.asc())
        .get()
        .await
}

/// The monitors being watched whose outage no enabled flow would hear of.
pub async fn silent_monitors() -> laravel::Result<Vec<Monitor>> {
    let monitors = Monitor::query()
        .filter(Monitor::paused.eq(false))
        .order_by(Monitor::name.asc())
        .order_by(Monitor::id.asc())
        .get()
        .await?;
    let mut silent = Vec::new();

    for monitor in monitors {
        if triggers_for(EventType::MonitorDown, &monitor).await?.is_empty() {
            silent.push(monitor);
        }
    }

    Ok(silent)
}

async fn start(event: &RecordedEvent, trigger: &FlowTrigger) -> laravel::Result<()> {
    let Some(run) = open_run(event, trigger.flow_id, trigger.flow_version_id).await? else {
        return Ok(());
    };
    let Some(version) = FlowVersion::find(run.flow_version_id).await? else {
        return Ok(());
    };

    let mut start = RunFlow { flow_run_id: run.id }
        .start()
        .unique(format!("flow_run:{}", run.id));

    for node in signalled_nodes(&version.graph) {
        start = start.claim(runtime::token(run.id, node));
    }

    start.await?;

    Ok(())
}

/// Writes the run of a flow for an event, unless the flow already ran for the event's incident.
/// Returns the run when its workflow is still to be started.
pub async fn open_run(event: &RecordedEvent, flow_id: Uuid, flow_version_id: Uuid) -> laravel::Result<Option<FlowRun>> {
    let dedupe_key = match event.incident_id {
        Some(incident_id) => format!("{flow_id}:{incident_id}"),
        None => format!("{flow_id}:{}", event.id),
    };

    db::table("flow_runs")
        .insert_or_ignore(values! {
            id: laravel::str::uuid7(),
            team_id: event.team_id,
            flow_id: flow_id,
            flow_version_id: flow_version_id,
            event_id: event.id,
            monitor_id: event.monitor_id,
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

    let (Some(flow), Some(version)) = (
        Flow::find(run.flow_id).await?,
        FlowVersion::find(run.flow_version_id).await?,
    ) else {
        return Ok(Settlement::Leave);
    };

    let graph = &version.graph;
    let follows_incident = graph
        .trigger()
        .is_some_and(|(_, kind, _)| kind == NodeKind::MonitorDown);
    let Some(node) = run
        .waiting_for
        .as_deref()
        .and_then(|id| graph.node(id))
        .filter(|_| follows_incident)
    else {
        return Ok(Settlement::Leave);
    };

    let kind = node.kind();
    let continues_on_resolve = kind == Some(NodeKind::WaitForResolve) && graph.is_connected(&node.id, "resolved");
    let hears_signals = matches!(kind, Some(NodeKind::WaitForResolve | NodeKind::Remind));

    if continues_on_resolve || (!flow.stop_on_resolve && hears_signals) {
        return Ok(Settlement::Resume(node.id.clone()));
    }

    if !flow.stop_on_resolve {
        return Ok(Settlement::Leave);
    }

    let workflow_run_id = run.workflow_run_id;
    runtime::end(&mut run, RunStatus::Cancelled, Some("resolved"), None).await?;

    Ok(Settlement::Cancel(workflow_run_id))
}
