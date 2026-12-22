//! What the automation pages get. The shapes are the contract in `resources/js/types/automations.ts`.

use std::collections::HashMap;

use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::automations::catalog::NodeKind;
use crate::automations::events::{EventType, Payload};
use crate::automations::graph::{Graph, Scope};
use crate::automations::options::Named;
use crate::automations::{flows, scope};
use crate::models::{
    AlertDelivery, DeliveryStatus, Flow, FlowOrigin, FlowRun, FlowRunStep, FlowVersion, Monitor, MonitorEnvironment,
    MonitorGroup, RecordedEvent, RunMode, RunStatus, Service, StepStatus, Tag, User,
};

#[derive(Clone, Debug, Serialize)]
pub struct RunSummary {
    pub id: Uuid,
    pub flow_version_number: i32,
    pub mode: RunMode,
    pub status: RunStatus,
    /// The trigger the run's event starts, which is how the pages name events.
    pub event_type: Option<NodeKind>,
    pub monitor: Option<Named>,
    pub service: Option<Named>,
    pub incident_id: Option<Uuid>,
    pub reason: Option<String>,
    pub error: Option<String>,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RunStep {
    pub node_id: String,
    pub status: StepStatus,
    pub handle: Option<String>,
    pub output: Option<Value>,
    pub error: Option<String>,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
    /// Where the step's alerts stand now, the latest one per channel; held alerts are in `output`.
    pub deliveries: Vec<DeliveryView>,
}

#[derive(Clone, Debug, Serialize)]
pub struct DeliveryView {
    pub channel: String,
    pub status: DeliveryStatus,
    pub error: Option<String>,
    /// The channel that could not deliver the alert, when this delivery is its backup's.
    pub backup_for: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RunTrace {
    pub run: RunSummary,
    pub steps: Vec<RunStep>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AutomationSummary {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub enabled: bool,
    pub origin: FlowOrigin,
    pub trigger_type: Option<NodeKind>,
    pub scope: Option<Scope>,
    pub scope_labels: Vec<String>,
    pub published_version: Option<i32>,
    pub has_unpublished_changes: bool,
    pub last_run: Option<RunSummary>,
    pub runs_last_7_days: u64,
    pub updated_at: Timestamp,
}

#[derive(Clone, Debug, Serialize)]
pub struct VersionView {
    pub id: Uuid,
    pub number: i32,
    pub graph: Graph,
    pub stop_on_resolve: bool,
    pub published_at: Option<Timestamp>,
    pub published_by: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct VersionSummary {
    pub id: Uuid,
    pub number: i32,
    pub published_at: Option<Timestamp>,
    pub published_by: Option<String>,
}

pub fn automation(flow: &Flow) -> Value {
    json!({
        "id": flow.id,
        "name": flow.name,
        "description": flow.description,
        "enabled": flow.enabled,
        "origin": flow.origin,
        "max_alerts_per_run": flow.max_alerts_per_run,
        "max_runs_per_hour": flow.max_runs_per_hour,
    })
}

pub fn heading(flow: &Flow) -> Value {
    json!({ "id": flow.id, "name": flow.name })
}

/// The automations for the overview, by name.
pub async fn automations() -> laravel::Result<Vec<AutomationSummary>> {
    let flows = scope::flows()
        .order_by(Flow::name.asc())
        .order_by(Flow::id.asc())
        .get()
        .await?;
    let since = laravel::now().timestamp().minus(7.days());
    let mut summaries = Vec::with_capacity(flows.len());

    for flow in flows {
        let published = flows::published(&flow).await?;
        let draft = flow
            .versions()
            .filter(FlowVersion::published_at.is_null())
            .first()
            .await?;
        let has_unpublished_changes = match (&draft, &published) {
            (Some(draft), Some(published)) => {
                draft.graph != published.graph || draft.stop_on_resolve != published.stop_on_resolve
            }
            (Some(_), None) => true,
            (None, _) => false,
        };

        let shown = published.as_ref().or(draft.as_ref());
        let trigger = shown.and_then(|version| version.graph.trigger());
        let scope = trigger.as_ref().map(|(_, _, scope)| scope.clone());
        let scope_labels = match &scope {
            Some(scope) => labels(scope).await?,
            None => Vec::new(),
        };

        let live = || scope::runs().filter(FlowRun::flow_id.eq(flow.id) & FlowRun::mode.eq(RunMode::Live));
        let last = live()
            .order_by(FlowRun::started_at.desc())
            .order_by(FlowRun::id.desc())
            .first()
            .await?;
        let runs_last_7_days = live().filter(FlowRun::started_at.gt(since)).count().await?;

        summaries.push(AutomationSummary {
            id: flow.id,
            name: flow.name,
            description: flow.description,
            enabled: flow.enabled,
            origin: flow.origin,
            trigger_type: trigger.map(|(_, kind, _)| kind),
            scope,
            scope_labels,
            published_version: published.map(|version| version.number),
            has_unpublished_changes,
            last_run: runs(last.as_slice()).await?.pop(),
            runs_last_7_days,
            updated_at: flow.updated_at,
        });
    }

    Ok(summaries)
}

/// The names behind a scope's ids, in their order. A deleted one leaves an empty name, so the order holds.
async fn labels(scope: &Scope) -> laravel::Result<Vec<String>> {
    let ids = scope.ids().to_vec();
    let names: HashMap<Uuid, String> = match scope {
        Scope::All => HashMap::new(),
        Scope::Monitor { .. } => named(Monitor::query().filter(Monitor::id.is_in(ids)).get().await?, |row| {
            (row.id, row.name)
        }),
        Scope::Group { .. } => named(
            MonitorGroup::query().filter(MonitorGroup::id.is_in(ids)).get().await?,
            |row| (row.id, row.name),
        ),
        Scope::Tag { .. } => named(Tag::query().filter(Tag::id.is_in(ids)).get().await?, |row| {
            (row.id, row.name)
        }),
        Scope::Environment { .. } => named(
            MonitorEnvironment::query()
                .filter(MonitorEnvironment::id.is_in(ids))
                .get()
                .await?,
            |row| (row.id, row.name),
        ),
        Scope::Service { .. } => named(Service::query().filter(Service::id.is_in(ids)).get().await?, |row| {
            (row.id, row.name)
        }),
    };

    Ok(scope
        .ids()
        .iter()
        .map(|id| names.get(id).cloned().unwrap_or_default())
        .collect())
}

fn named<T>(rows: Vec<T>, pair: impl Fn(T) -> (Uuid, String)) -> HashMap<Uuid, String> {
    rows.into_iter().map(pair).collect()
}

pub async fn version(version: FlowVersion) -> laravel::Result<VersionView> {
    let published_by = match version.published_by {
        Some(id) => User::find(id).await?.map(|user| user.name),
        None => None,
    };

    Ok(VersionView {
        id: version.id,
        number: version.number,
        graph: version.graph,
        stop_on_resolve: version.stop_on_resolve,
        published_at: version.published_at,
        published_by,
    })
}

/// The published versions of a flow, newest first.
pub async fn versions(flow: &Flow) -> laravel::Result<Vec<VersionSummary>> {
    let versions = flow
        .versions()
        .filter(FlowVersion::published_at.is_not_null())
        .order_by(FlowVersion::number.desc())
        .get()
        .await?;
    let publishers: Vec<Uuid> = versions.iter().filter_map(|version| version.published_by).collect();
    let names = named(User::query().filter(User::id.is_in(publishers)).get().await?, |user| {
        (user.id, user.name)
    });

    Ok(versions
        .into_iter()
        .map(|version| VersionSummary {
            id: version.id,
            number: version.number,
            published_at: version.published_at,
            published_by: version.published_by.and_then(|id| names.get(&id).cloned()),
        })
        .collect())
}

/// The latest real runs of a flow. Test runs only show right after they are made.
pub async fn recent_runs(flow: &Flow, limit: u64) -> laravel::Result<Vec<RunSummary>> {
    let rows = scope::runs()
        .filter(FlowRun::flow_id.eq(flow.id) & FlowRun::mode.eq(RunMode::Live))
        .order_by(FlowRun::started_at.desc())
        .order_by(FlowRun::id.desc())
        .limit(limit)
        .get()
        .await?;

    runs(&rows).await
}

pub async fn runs(rows: &[FlowRun]) -> laravel::Result<Vec<RunSummary>> {
    let ids = |pick: fn(&FlowRun) -> Option<Uuid>| -> Vec<Uuid> { rows.iter().filter_map(pick).collect() };

    let numbers: HashMap<Uuid, i32> = FlowVersion::query()
        .filter(FlowVersion::id.is_in(ids(|run| Some(run.flow_version_id))))
        .get()
        .await?
        .into_iter()
        .map(|version| (version.id, version.number))
        .collect();
    let events: HashMap<Uuid, RecordedEvent> = scope::events()
        .filter(RecordedEvent::id.is_in(ids(|run| Some(run.event_id))))
        .get()
        .await?
        .into_iter()
        .map(|event| (event.id, event))
        .collect();
    let monitors = named(
        Monitor::query()
            .filter(Monitor::id.is_in(ids(|run| run.monitor_id)))
            .get()
            .await?,
        |monitor| (monitor.id, monitor.name),
    );

    let services = named(
        Service::query()
            .filter(Service::id.is_in(ids(|run| run.service_id)))
            .get()
            .await?,
        |service| (service.id, service.name),
    );

    Ok(rows
        .iter()
        .map(|run| {
            let event = events.get(&run.event_id);
            // What was deleted is still named the way the event knew it...
            let monitor = run.monitor_id.and_then(|id| {
                let name = monitors.get(&id).cloned().or_else(|| {
                    event
                        .and_then(|event| Payload::of(event).monitor)
                        .map(|monitor| monitor.name)
                })?;

                Some(Named { id, name })
            });

            let service = run.service_id.and_then(|id| {
                let name = services.get(&id).cloned().or_else(|| {
                    event
                        .and_then(|event| Payload::of(event).service)
                        .map(|service| service.name)
                })?;

                Some(Named { id, name })
            });

            RunSummary {
                id: run.id,
                flow_version_number: numbers.get(&run.flow_version_id).copied().unwrap_or(0),
                mode: run.mode,
                status: run.status,
                event_type: event
                    .and_then(|event| EventType::named(&event.kind))
                    .map(NodeKind::of_event),
                monitor,
                service,
                incident_id: run.incident_id,
                reason: run.reason.clone(),
                error: run.error.clone(),
                started_at: run.started_at,
                finished_at: run.finished_at,
            }
        })
        .collect())
}

/// A run with what each node did. A node that repeats, such as a reminder, is told as one step:
/// where its rounds sent to, and how many there were.
pub async fn trace(run: &FlowRun) -> laravel::Result<RunTrace> {
    let rows = FlowRunStep::query()
        .filter(FlowRunStep::flow_run_id.eq(run.id))
        .order_by(FlowRunStep::started_at.asc())
        .order_by(FlowRunStep::id.asc())
        .get()
        .await?;
    let mut steps: Vec<RunStep> = Vec::new();

    for row in rows {
        let is_round = row.step != row.node_id;

        match steps.iter_mut().find(|step| step.node_id == row.node_id) {
            Some(step) if is_round => fold_round(step, &row),
            Some(step) => {
                *step = RunStep {
                    output: merged(step.output.take(), row.output.clone()),
                    ..own(row)
                }
            }
            None => steps.push(own(row)),
        }
    }

    attach_deliveries(run, &mut steps).await?;

    let run = runs(std::slice::from_ref(run))
        .await?
        .pop()
        .ok_or_else(|| laravel::Error::msg("the run has no summary"))?;

    Ok(RunTrace { run, steps })
}

async fn attach_deliveries(run: &FlowRun, steps: &mut [RunStep]) -> laravel::Result<()> {
    let deliveries = scope::deliveries()
        .filter(AlertDelivery::flow_run_id.eq(run.id))
        .order_by(AlertDelivery::created_at.desc())
        .order_by(AlertDelivery::id.desc())
        .get()
        .await?;
    let channel_of = |delivery_id: Uuid| {
        deliveries
            .iter()
            .find(|delivery| delivery.id == delivery_id)
            .map(|delivery| delivery.channel_name.clone())
    };

    for delivery in deliveries
        .iter()
        .filter(|delivery| delivery.status != DeliveryStatus::Held)
    {
        let Some(node_id) = &delivery.node_id else {
            continue;
        };
        let channel = &delivery.channel_name;
        let Some(step) = steps.iter_mut().find(|step| step.node_id == *node_id) else {
            continue;
        };
        let backup_for = delivery.backup_for_id.and_then(channel_of);

        // A reminder writes a delivery each round; the newest says how the channel is doing.
        if step
            .deliveries
            .iter()
            .any(|shown| shown.channel == *channel && shown.backup_for == backup_for)
        {
            continue;
        }

        step.deliveries.push(DeliveryView {
            channel: channel.clone(),
            status: delivery.status,
            error: delivery.error.clone(),
            backup_for,
        });
    }

    for step in steps.iter_mut() {
        step.deliveries.reverse();
    }

    Ok(())
}

fn own(row: FlowRunStep) -> RunStep {
    RunStep {
        node_id: row.node_id,
        status: row.status,
        handle: row.handle,
        output: row.output,
        error: row.error,
        started_at: row.started_at,
        finished_at: row.finished_at,
        deliveries: Vec::new(),
    }
}

fn fold_round(step: &mut RunStep, round: &FlowRunStep) {
    let mut output = match step.output.take() {
        Some(Value::Object(output)) => output,
        _ => Map::new(),
    };

    if let Some(Value::Object(sent)) = &round.output {
        for key in ["sent_to", "would_send_to", "held", "held_by"] {
            if let Some(names) = sent.get(key) {
                output.insert(key.to_owned(), names.clone());
            }
        }
    }

    if round.status == StepStatus::Succeeded && step.handle.is_none() {
        let times = output.get("times").and_then(Value::as_u64).unwrap_or(0);
        output.insert("times".to_owned(), json!(times + 1));
    }

    step.output = Some(Value::Object(output));
}

/// What a node's rounds said, kept under what the node said when it was left.
fn merged(rounds: Option<Value>, last: Option<Value>) -> Option<Value> {
    match (rounds, last) {
        (Some(Value::Object(mut rounds)), Some(Value::Object(last))) => {
            rounds.extend(last);

            Some(Value::Object(rounds))
        }
        (rounds, last) => last.or(rounds),
    }
}
