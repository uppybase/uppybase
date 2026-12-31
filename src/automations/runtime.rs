//! Runs a flow's graph for one event. Every node is a recorded step, and the walk branches only on
//! what steps returned, so a run replayed after a sleep, a deploy or a crash takes the same path.

use std::collections::{HashMap, HashSet};
use std::future::{Future, IntoFuture};
use std::pin::Pin;

use laravel::db;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::workflow::{Inbox, Run, RunId, Token};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::actions::alerts::{Alert, Outage, ServiceNews};
use crate::actions::logs::{self, Event};
use crate::actions::maintenance::{self, Maintenance};
use crate::actions::{page_outages, page_subscribers, services};
use crate::automations::effects::{self, Occurrence, Purpose};
use crate::automations::events::{self, EventType, Payload};
use crate::automations::graph::{
    Condition, ConditionField, ConditionOperator, ConditionRule, ConditionValue, Config, Graph, Matching, Node, Notify,
    NotifyAlerted, Remind, Targets,
};
use crate::automations::scope;
use crate::automations::subject::Subject;
use crate::automations::validation::{MAX_REMINDER_ROUNDS, MAX_STEPS};
use crate::automations::{limits, notices};
use crate::models::{
    AlertDelivery, DeliveryKind, DeliveryStatus, DisplayStatus, Flow, FlowRun, FlowRunStep, FlowVersion, Incident,
    RecordedEvent, RunMode, RunStatus, Service, ServiceStatus, StepStatus, Tag,
};

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What a waiting run can be told from outside.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Signal {
    /// The run's incident ended.
    Resolved,
}

/// The token a waiting node listens on. A run claims the tokens of its nodes when it starts, so a
/// signal sent just before the node is reached still arrives.
pub fn token(flow_run_id: Uuid, node_id: &str) -> Token<Signal> {
    Token::new(format!("flow_run:{flow_run_id}:{node_id}"))
}

/// How a run moves through time: durably on the queue, or in one go for a test.
pub enum Driver<'a> {
    Durable(&'a Run),
    /// Nothing sleeps, and a waiting node leaves by the handle chosen for it here, by node id.
    Inline(&'a HashMap<String, String>),
}

impl Driver<'_> {
    // Steps are boxed as they are handed over: nested inline, a walk's future outgrows a thread's stack...
    fn step<'s, T, W>(&'s self, name: String, work: W) -> BoxFuture<'s, laravel::Result<T>>
    where
        W: Future<Output = laravel::Result<T>> + Send + 's,
        T: Serialize + DeserializeOwned + Send + 's,
    {
        match self {
            Driver::Durable(run) => run.step(name, work).into_future(),
            Driver::Inline(_) => Box::pin(work),
        }
    }

    async fn sleep(&self, name: &str, seconds: u32) -> laravel::Result<()> {
        match self {
            Driver::Durable(run) => run.sleep(i64::from(seconds).seconds()).named(name).await,
            Driver::Inline(_) => Ok(()),
        }
    }

    async fn wait(&self, flow_run_id: Uuid, node_id: &str, seconds: u32) -> laravel::Result<Option<Signal>> {
        match self {
            Driver::Durable(run) => {
                run.wait_for(token(flow_run_id, node_id))
                    .timeout(i64::from(seconds).seconds())
                    .await
            }
            Driver::Inline(decisions) => Ok(decisions
                .get(node_id)
                .filter(|handle| handle.as_str() == "resolved")
                .map(|_| Signal::Resolved)),
        }
    }

    /// Where a repeating node hears signals between its rounds.
    fn inbox(&self, flow_run_id: Uuid, node_id: &str) -> Option<Inbox<'_, Signal>> {
        match self {
            Driver::Durable(run) => Some(run.inbox_for(token(flow_run_id, node_id))),
            Driver::Inline(_) => None,
        }
    }

    fn workflow_run_id(&self) -> Option<RunId> {
        match self {
            Driver::Durable(run) => Some(run.id()),
            Driver::Inline(_) => None,
        }
    }
}

/// What a run needs to know for its whole life, read once.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Plan {
    graph: Graph,
    trigger: String,
    event: EventType,
    mode: RunMode,
    stop_on_resolve: bool,
}

impl Plan {
    /// Whether the run is about something that may end while it runs, such as an incident.
    fn follows_outage(&self) -> bool {
        self.event.opens_trouble() && self.mode == RunMode::Live
    }
}

/// How a step left its node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Outcome {
    /// By this handle.
    Took { handle: String },
    /// Not yet: the node waits this long, or for a signal.
    Parked { seconds: u32 },
    /// The run ended in the step.
    Ended,
}

impl Outcome {
    fn took(handle: &str) -> Self {
        Outcome::Took {
            handle: handle.to_owned(),
        }
    }
}

/// Where the walk is: a node, and what the path to it has been through.
struct At<'a> {
    run_id: Uuid,
    plan: &'a Plan,
    node: &'a Node,
    /// Past a wait that saw the incident resolve; what follows is meant to run after the resolve.
    past_resolve: bool,
    /// Past a wait that timed out.
    escalated: bool,
}

// The run's own steps. A node's steps are named after its id, which holds no colon, so these stay apart.
const LOAD: &str = ":load";
const FINISH: &str = ":finish";

/// Walks the graph from its trigger. Several nodes on one handle run one after another, top to bottom.
pub async fn run(flow_run_id: Uuid, driver: &Driver<'_>) -> laravel::Result<()> {
    let loaded = driver
        .step(LOAD.into(), Box::pin(load(flow_run_id, driver.workflow_run_id())))
        .await?;
    let Some(plan) = loaded else {
        return Ok(());
    };

    let graph = &plan.graph;
    // Each node waits with what its own path has been through: a branch drawn next to a wait is not
    // past the resolve that wait saw...
    let mut pending = vec![(plan.trigger.as_str(), false, false)];
    let mut visited = HashSet::new();
    let mut steps = 0;

    while let Some((id, past_resolve, escalated)) = pending.pop() {
        let Some(node) = graph.node(id) else {
            continue;
        };

        // A node that two paths lead to runs once, the first time it is reached...
        if !visited.insert(id) {
            continue;
        }

        let at = At {
            run_id: flow_run_id,
            plan: &plan,
            node,
            past_resolve,
            escalated,
        };

        let Outcome::Took { handle } = Box::pin(visit(driver, &at, &mut steps)).await? else {
            return Ok(());
        };

        let past_resolve = past_resolve || handle == "resolved";
        let escalated = escalated || handle == "timeout";

        pending.extend(
            graph
                .targets(id, &handle)
                .into_iter()
                .rev()
                .map(|target| (target.id.as_str(), past_resolve, escalated)),
        );
    }

    driver.step(FINISH.into(), Box::pin(finish(flow_run_id))).await
}

/// What a step does at its node.
enum Work<'a> {
    Pass,
    Decide(&'a Condition),
    Hold(u32),
    Release,
    AwaitResolve,
    StopWaiting(Option<Signal>),
    Announce(&'a Notify, u32),
    TellSubscribers(u32),
    FollowUp(&'a NotifyAlerted),
    StartReminding(&'a Remind),
    RemindAgain(&'a Remind, u32),
    Reject(String),
    StopAtLimit,
}

// The step's future is built and boxed here, off the walk's own stack: built in place, a debug
// build's frames for all of these add up to more than a worker thread has...
fn work<'a>(at: &'a At<'a>, work: Work<'a>) -> BoxFuture<'a, laravel::Result<Outcome>> {
    match work {
        Work::Pass => Box::pin(pass(at)),
        Work::Decide(condition) => Box::pin(decide(at, condition)),
        Work::Hold(seconds) => Box::pin(hold(at, seconds)),
        Work::Release => Box::pin(release(at)),
        Work::AwaitResolve => Box::pin(await_resolve(at)),
        Work::StopWaiting(signal) => Box::pin(stop_waiting(at, signal)),
        Work::Announce(notify, round) => Box::pin(announce(at, notify, round)),
        Work::TellSubscribers(round) => Box::pin(tell_subscribers(at, round)),
        Work::FollowUp(notify) => Box::pin(follow_up(at, notify)),
        Work::StartReminding(remind) => Box::pin(start_reminding(at, remind)),
        Work::RemindAgain(remind, round) => Box::pin(remind_again(at, remind, round)),
        Work::Reject(error) => Box::pin(reject(at, error)),
        Work::StopAtLimit => Box::pin(stop_at_limit(at)),
    }
}

async fn visit(driver: &Driver<'_>, at: &At<'_>, steps: &mut usize) -> laravel::Result<Outcome> {
    let id = at.node.id.as_str();

    *steps += 1;
    if *steps > MAX_STEPS {
        return driver.step(format!("{id}:limit"), work(at, Work::StopAtLimit)).await;
    }

    let config = match at.node.kind().ok_or_else(|| "unknown node type".to_owned()) {
        Ok(kind) => kind.parse(at.node),
        Err(error) => Err(error),
    };

    match &config {
        Err(error) => driver.step(id.to_owned(), work(at, Work::Reject(error.clone()))).await,
        Ok(Config::Trigger { .. }) => driver.step(id.to_owned(), work(at, Work::Pass)).await,
        Ok(Config::Condition(condition)) => driver.step(id.to_owned(), work(at, Work::Decide(condition))).await,
        Ok(Config::Delay(delay)) => {
            let held = driver.step(id.to_owned(), work(at, Work::Hold(delay.seconds))).await?;
            let Outcome::Parked { seconds } = held else {
                return Ok(Outcome::Ended);
            };

            if seconds > 0 {
                driver.sleep(id, seconds).await?;
            }

            driver.step(format!("{id}:left"), work(at, Work::Release)).await
        }
        Ok(Config::WaitForResolve(wait)) => {
            let entered = driver.step(id.to_owned(), work(at, Work::AwaitResolve)).await?;
            let Outcome::Parked { .. } = entered else {
                return Ok(entered);
            };

            let signal = driver.wait(at.run_id, id, wait.timeout_seconds).await?;

            driver
                .step(format!("{id}:left"), work(at, Work::StopWaiting(signal)))
                .await
        }
        Ok(config @ (Config::Notify(_) | Config::NotifySubscribers)) => {
            let look = |round| match config {
                Config::Notify(notify) => Work::Announce(notify, round),
                _ => Work::TellSubscribers(round),
            };
            let mut outcome = driver.step(id.to_owned(), work(at, look(0))).await?;
            let mut round = 0;

            // Postponed while the monitor is left alone: it looks again when that should be over...
            while let Outcome::Parked { seconds } = outcome {
                round += 1;
                driver.sleep(&format!("{id}#{round}"), seconds).await?;

                outcome = driver.step(format!("{id}#{round}"), work(at, look(round))).await?;
            }

            Ok(outcome)
        }
        Ok(Config::NotifyAlerted(notify)) => driver.step(id.to_owned(), work(at, Work::FollowUp(notify))).await,
        Ok(Config::Remind(remind)) => {
            let mut outcome = driver
                .step(format!("{id}#0"), work(at, Work::StartReminding(remind)))
                .await?;
            let mut inbox = driver.inbox(at.run_id, id);
            let mut round = 0;

            while let Outcome::Parked { seconds } = outcome {
                round += 1;

                // A signal only cuts the pause short; the step looks at the incident itself...
                if let Some(inbox) = &mut inbox {
                    inbox.next().timeout(i64::from(seconds).seconds()).await?;
                }

                outcome = driver
                    .step(format!("{id}#{round}"), work(at, Work::RemindAgain(remind, round)))
                    .await?;
            }

            Ok(outcome)
        }
    }
}

async fn load(flow_run_id: Uuid, workflow_run_id: Option<RunId>) -> laravel::Result<Option<Plan>> {
    let Some(mut run) = scope::runs().filter(FlowRun::id.eq(flow_run_id)).first().await? else {
        return Ok(None);
    };

    if !run.is_live() {
        return Ok(None);
    }

    let (Some(_), Some(version)) = (
        Flow::find(run.flow_id).await?,
        FlowVersion::find(run.flow_version_id).await?,
    ) else {
        return Ok(None);
    };

    let trigger = version
        .graph
        .trigger()
        .and_then(|(node, kind, _)| Some((node.id.clone(), kind.event()?)));
    let Some((trigger, event)) = trigger else {
        end(
            &mut run,
            RunStatus::Failed,
            None,
            Some("The flow has no trigger.".into()),
        )
        .await?;
        return Ok(None);
    };

    if run.workflow_run_id.is_none() && workflow_run_id.is_some() {
        update!(run { workflow_run_id }).await?;
    }

    Ok(Some(Plan {
        graph: version.graph,
        trigger,
        event,
        mode: run.mode,
        stop_on_resolve: version.stop_on_resolve,
    }))
}

/// What a step finds when it starts: the run, locked until the step's transaction ends, and what the run is about.
struct Scene {
    run: FlowRun,
    event: RecordedEvent,
    subject: Subject,
    outage: Option<Outage>,
    /// The incident ended, and the path here is not one that was meant to follow that.
    is_resolved: bool,
}

impl Scene {
    /// Opens a step, or returns `None` when the run is over: it ended already, its subject is gone,
    /// or its incident resolved and the flow stops then. `stays` lets a node carry on past a resolve.
    async fn open(at: &At<'_>, stays: bool) -> laravel::Result<Option<Scene>> {
        // The lock orders this step against the resolve settling the run, which takes it too...
        let run = scope::runs()
            .filter(FlowRun::id.eq(at.run_id))
            .lock_for_update()
            .first()
            .await?;
        let Some(mut run) = run.filter(FlowRun::is_live) else {
            return Ok(None);
        };

        let event = scope::events()
            .filter(RecordedEvent::id.eq(run.event_id))
            .first()
            .await?;
        let subject = match &event {
            Some(event) => Subject::of(event).await?,
            None => None,
        };
        let (Some(event), Some(subject)) = (event, subject) else {
            let reason = match at.plan.event.is_about_service() {
                true => "service_deleted",
                false => "monitor_deleted",
            };
            end(&mut run, RunStatus::Cancelled, Some(reason), None).await?;
            return Ok(None);
        };

        let outage = outage(at.plan, &run, &event).await?;

        let is_resolved = at.plan.follows_outage()
            && !at.past_resolve
            && outage.as_ref().is_none_or(|outage| outage.resolved_at.is_some());

        if is_resolved && at.plan.stop_on_resolve && !stays {
            end(&mut run, RunStatus::Cancelled, Some("resolved"), None).await?;
            return Ok(None);
        }

        Ok(Some(Scene {
            run,
            event,
            subject,
            outage,
            is_resolved,
        }))
    }

    /// A test shows what would be sent, muted or not.
    fn is_muted(&self) -> bool {
        self.run.mode == RunMode::Live
            && matches!(&self.subject, Subject::Service(service) if service.muted_at.is_some())
    }

    fn occurrence<'a>(&'a self, at: &At<'_>) -> Occurrence<'a> {
        let current = self
            .subject
            .monitor()
            .and_then(|monitor| monitor.certificate_expires_at);

        Occurrence {
            event: &self.event,
            event_type: at.plan.event,
            subject: &self.subject,
            outage: self.outage.as_ref(),
            certificate_expires_at: Payload::of(&self.event)
                .certificate
                .map(|certificate| certificate.expires_at)
                .or(current),
            escalated: at.escalated,
        }
    }
}

/// The trouble a run is about. A test shows it as the event found it; a live run looks at how it stands now.
async fn outage(plan: &Plan, run: &FlowRun, event: &RecordedEvent) -> laravel::Result<Option<Outage>> {
    let payload = Payload::of(event);
    let snapshot = payload.incident.map(|incident| Outage {
        incident_id: event.incident_id,
        cause: incident.cause,
        started_at: incident.started_at,
        resolved_at: incident.resolved_at,
    });

    if plan.event.is_about_service() {
        // Read from the events and not from the incident: that one reopens when the service soon goes down again,
        // which is a new event with a run of its own...
        let resolved_at = match plan.follows_outage() {
            true => events::ended_at(event).await?,
            false => snapshot.as_ref().and_then(|outage| outage.resolved_at),
        };
        let outage = snapshot.or_else(|| {
            plan.event.opens_trouble().then(|| Outage {
                incident_id: None,
                cause: payload.service.map(|service| service.cause()),
                started_at: event.occurred_at,
                resolved_at: None,
            })
        });

        return Ok(outage.map(|outage| Outage { resolved_at, ..outage }));
    }

    match (plan.mode, run.incident_id) {
        (RunMode::Live, Some(id)) => Ok(Incident::find(id).await?.as_ref().map(Outage::from)),
        _ => Ok(snapshot),
    }
}

async fn pass(at: &At<'_>) -> laravel::Result<Outcome> {
    db::transaction(async |_| {
        let Some(scene) = Scene::open(at, true).await? else {
            return Ok(Outcome::Ended);
        };

        let cause = scene.outage.as_ref().map(|outage| outage.cause.clone());
        let output = match &scene.subject {
            Subject::Monitor(monitor) => json!({ "monitor": monitor.name, "incident": cause }),
            Subject::Service(service) => json!({ "service": service.name, "incident": cause }),
        };

        leave(&scene.run, at, StepStatus::Succeeded, "next", Some(output)).await
    })
    .await
}

async fn decide(at: &At<'_>, condition: &Condition) -> laravel::Result<Outcome> {
    db::transaction(async |_| {
        let Some(scene) = Scene::open(at, false).await? else {
            return Ok(Outcome::Ended);
        };

        let down_for = scene.outage.as_ref().map_or(0, |outage| {
            let until = outage.resolved_at.unwrap_or_else(|| laravel::now().timestamp());

            (until.as_second() - outage.started_at.as_second()).max(0)
        });
        let is_met = Traits::of(&scene.subject).await?.meet(condition, down_for);

        let handle = if is_met { "true" } else { "false" };

        leave(
            &scene.run,
            at,
            StepStatus::Succeeded,
            handle,
            Some(json!({ "matched": is_met })),
        )
        .await
    })
    .await
}

/// What a condition can ask of a subject. A service has no tags, environment or kind of its own.
#[derive(Default)]
pub struct Traits {
    monitor: Option<Uuid>,
    service: Option<Uuid>,
    group: Option<Uuid>,
    environment: Option<Uuid>,
    tags: Vec<Uuid>,
    kind: Option<Value>,
}

impl Traits {
    pub async fn of(subject: &Subject) -> laravel::Result<Self> {
        Ok(match subject {
            Subject::Monitor(monitor) => Self {
                monitor: Some(monitor.id),
                service: services::of_monitor(monitor.id).await?,
                group: monitor.group_id,
                environment: monitor.environment_id,
                tags: monitor.tags().query().pluck(Tag::id).await?,
                kind: Some(json!(monitor.probe.kind())),
            },
            Subject::Service(service) => Self {
                service: Some(service.id),
                group: service.group_id,
                ..Self::default()
            },
        })
    }

    /// Whether the condition holds for a subject that has been in trouble for so many seconds.
    pub fn meet(&self, condition: &Condition, down_for: i64) -> bool {
        let passes = |rule: &ConditionRule| holds(rule, down_for, self);

        match condition.matching {
            Matching::All => condition.rules.iter().all(passes),
            Matching::Any => condition.rules.iter().any(passes),
        }
    }
}

fn holds(rule: &ConditionRule, down_for: i64, traits: &Traits) -> bool {
    let listed = |ids: &[Uuid]| match &rule.value {
        ConditionValue::List(values) => values
            .iter()
            .filter_map(|value| value.parse::<Uuid>().ok())
            .any(|id| ids.contains(&id)),
        ConditionValue::Number(_) => false,
    };

    let is_in = match rule.field {
        ConditionField::Monitor => listed(traits.monitor.as_slice()),
        ConditionField::Group => listed(traits.group.as_slice()),
        ConditionField::Environment => listed(traits.environment.as_slice()),
        ConditionField::Tag => listed(&traits.tags),
        ConditionField::Service => listed(traits.service.as_slice()),
        ConditionField::MonitorKind => {
            let is_kind = |value: &String| traits.kind.as_ref().is_some_and(|kind| kind == value.as_str());

            matches!(&rule.value, ConditionValue::List(values) if values.iter().any(is_kind))
        }
        ConditionField::DownForSeconds => {
            let ConditionValue::Number(seconds) = rule.value else {
                return false;
            };

            return match rule.operator {
                ConditionOperator::Gte => down_for >= seconds,
                ConditionOperator::Lte => down_for <= seconds,
                ConditionOperator::In | ConditionOperator::NotIn => false,
            };
        }
    };

    match rule.operator {
        ConditionOperator::In => is_in,
        ConditionOperator::NotIn => !is_in,
        ConditionOperator::Gte | ConditionOperator::Lte => false,
    }
}

async fn hold(at: &At<'_>, seconds: u32) -> laravel::Result<Outcome> {
    db::transaction(async |_| {
        let Some(mut scene) = Scene::open(at, false).await? else {
            return Ok(Outcome::Ended);
        };

        // Nothing is left to wait for once the incident is over, and what follows skips itself too.
        let seconds = match scene.is_resolved {
            true => 0,
            false => seconds.saturating_sub(waited_before(at, &scene, seconds).await?),
        };

        park(&mut scene.run, at, &at.node.id).await?;

        Ok(Outcome::Parked { seconds })
    })
    .await
}

/// A service that keeps getting into the same trouble shortly after it was over has been waiting all along. Without
/// this, a part that fails every few minutes would start the wait over each time and never be told of. The seconds
/// count from the last time the flow did tell of it, so it also is not told of at every failure.
async fn waited_before(at: &At<'_>, scene: &Scene, seconds: u32) -> laravel::Result<u32> {
    let graph = &at.plan.graph;
    let is_first = graph
        .targets(&at.plan.trigger, "next")
        .iter()
        .any(|node| node.id == at.node.id);

    if !is_first
        || at.plan.mode == RunMode::Test
        || !matches!(at.plan.event, EventType::ServiceDegraded | EventType::ServiceAtRisk)
    {
        return Ok(0);
    }

    let event = &scene.event;
    // Twice the wait, as trouble that began just before it reaches into it...
    let earlier = events::before(event, 2 * i64::from(seconds)).await?;
    let mut since = event.occurred_at;

    // Newest first, and each time in trouble is one event with its end right after it...
    for [end, start] in earlier.as_chunks::<2>().0 {
        let is_soon = since.as_second() - end.occurred_at.as_second() <= SOON;

        if end.kind != EventType::ServiceUp.name()
            || start.kind != event.kind
            || !is_soon
            || has_told(&scene.run, start).await?
        {
            break;
        }

        since = start.occurred_at;
    }

    Ok(u32::try_from(event.occurred_at.as_second() - since.as_second()).unwrap_or(0))
}

/// Trouble that comes back within this many seconds counts as the same, as it does for a service's incident.
const SOON: i64 = 5 * 60;

/// Whether the run's flow sent anything about an earlier event.
async fn has_told(run: &FlowRun, event: &RecordedEvent) -> laravel::Result<bool> {
    let runs = scope::runs()
        .filter(FlowRun::flow_id.eq(run.flow_id) & FlowRun::event_id.eq(event.id) & FlowRun::mode.eq(RunMode::Live))
        .pluck(FlowRun::id)
        .await?;

    scope::deliveries()
        .filter(AlertDelivery::flow_run_id.is_in(runs) & AlertDelivery::status.is_in(DeliveryStatus::OUT))
        .exists()
        .await
}

async fn release(at: &At<'_>) -> laravel::Result<Outcome> {
    db::transaction(async |_| {
        let Some(mut scene) = Scene::open(at, false).await? else {
            return Ok(Outcome::Ended);
        };

        unpark(&mut scene.run).await?;

        let waited = waited(&scene.run, &at.node.id).await?;

        leave(
            &scene.run,
            at,
            StepStatus::Succeeded,
            "next",
            Some(json!({ "waited": waited })),
        )
        .await
    })
    .await
}

async fn await_resolve(at: &At<'_>) -> laravel::Result<Outcome> {
    db::transaction(async |_| {
        let Some(mut scene) = Scene::open(at, true).await? else {
            return Ok(Outcome::Ended);
        };

        if scene.is_resolved {
            return leave(
                &scene.run,
                at,
                StepStatus::Succeeded,
                "resolved",
                Some(json!({ "outcome": "resolved", "waited": 0 })),
            )
            .await;
        }

        park(&mut scene.run, at, &at.node.id).await?;

        Ok(Outcome::Parked { seconds: 0 })
    })
    .await
}

async fn stop_waiting(at: &At<'_>, signal: Option<Signal>) -> laravel::Result<Outcome> {
    db::transaction(async |_| {
        let Some(mut scene) = Scene::open(at, true).await? else {
            return Ok(Outcome::Ended);
        };

        // A resolve that lands together with the timeout still counts as a resolve...
        let handle = match signal {
            Some(Signal::Resolved) => "resolved",
            None if scene.is_resolved => "resolved",
            None => "timeout",
        };

        unpark(&mut scene.run).await?;

        let waited = waited(&scene.run, &at.node.id).await?;

        leave(
            &scene.run,
            at,
            StepStatus::Succeeded,
            handle,
            Some(json!({ "outcome": handle, "waited": waited })),
        )
        .await
    })
    .await
}

/// Sends what a notify node has to say. `round` counts how often it was postponed before.
async fn announce(at: &At<'_>, notify: &Notify, round: u32) -> laravel::Result<Outcome> {
    db::transaction(async |_| {
        let Some(mut scene) = Scene::open(at, false).await? else {
            return Ok(Outcome::Ended);
        };

        if let Some(recorded) = recorded(&scene.run, &at.node.id).await? {
            return Ok(recorded);
        }

        if round > 0 {
            unpark(&mut scene.run).await?;
        }

        if scene.is_resolved {
            return leave(
                &scene.run,
                at,
                StepStatus::Skipped,
                "next",
                Some(json!({ "reason": "resolved" })),
            )
            .await;
        }

        // An outage is not brought up, by an alert that was delayed or an escalation, while its monitor
        // is left alone. It is once that is over, if the monitor is still down then...
        let quiet = match at.plan.follows_outage() && !at.past_resolve {
            true => Quiet::of(&scene.subject, at.plan.event).await?,
            false => None,
        };

        // What is over is not kept for later: nobody needs to hear next week that it recovered...
        if quiet.is_none() && scene.is_muted() {
            return leave_muted(&scene, at).await;
        }

        if let Some(quiet) = quiet {
            return postpone(&mut scene, at, &quiet, round).await;
        }

        let channels = effects::channels(&notify.targets, &scene.subject).await?;

        if channels.is_empty() && matches!(notify.targets, Targets::Channels { .. }) {
            return fail_node(&mut scene, at, "None of the chosen channels exists and is enabled.").await;
        }

        let occurrence = scene.occurrence(at);
        let Some(alert) = occurrence.alert(Purpose::Announce, notify.message.as_ref())? else {
            return leave(
                &scene.run,
                at,
                StepStatus::Skipped,
                "next",
                Some(json!({ "reason": "nothing_to_say" })),
            )
            .await;
        };

        let kind = occurrence.delivery_kind(Purpose::Announce);
        let mut output = effects::send(&scene.run, &at.node.id, kind, &alert, channels).await?;

        if round > 0 {
            output["postponed_until"] = json!(laravel::now().timestamp());
        }

        leave(&scene.run, at, StepStatus::Succeeded, "next", Some(output)).await
    })
    .await
}

/// Keeps what a node has to say for when its subject is no longer left alone.
async fn postpone(scene: &mut Scene, at: &At<'_>, quiet: &Quiet, round: u32) -> laravel::Result<Outcome> {
    if round >= MAX_POSTPONEMENTS {
        return skip(scene, at, "quiet").await;
    }

    let output = json!({ "postponed_until": quiet.until, "reason": quiet.reason });
    write_step(
        &scene.run,
        &at.node.id,
        &at.node.id,
        StepStatus::Waiting,
        None,
        Some(output),
        None,
    )
    .await?;
    update!(scene.run {
        status: RunStatus::Waiting,
        waiting_for: Some(at.node.id.clone()),
    })
    .await?;

    Ok(Outcome::Parked {
        seconds: quiet.seconds(),
    })
}

/// Has the status pages that show the outage email their subscribers. They bundle it with what else goes down, so
/// nothing leaves from here.
async fn tell_subscribers(at: &At<'_>, round: u32) -> laravel::Result<Outcome> {
    db::transaction(async |_| {
        let Some(mut scene) = Scene::open(at, false).await? else {
            return Ok(Outcome::Ended);
        };

        if let Some(recorded) = recorded(&scene.run, &at.node.id).await? {
            return Ok(recorded);
        }

        if round > 0 {
            unpark(&mut scene.run).await?;
        }

        if at.past_resolve || scene.is_resolved {
            return skip(&scene, at, "resolved").await;
        }

        if scene.run.mode == RunMode::Test {
            let mut names = Vec::new();
            for page in page_outages::covering(&concerned(&scene).await?).await? {
                let count = page_subscribers::count(&page).await?;
                names.push(format!("{} ({count})", page.name));
            }

            return leave(
                &scene.run,
                at,
                StepStatus::Succeeded,
                "next",
                Some(json!({ "would_email": names })),
            )
            .await;
        }

        if let Some(quiet) = Quiet::of(&scene.subject, at.plan.event).await? {
            return postpone(&mut scene, at, &quiet, round).await;
        }

        let pages = page_outages::open(&concerned(&scene).await?).await?;
        if pages.is_empty() {
            return skip(&scene, at, "no_pages").await;
        }

        let names: Vec<&str> = pages.iter().map(|page| page.name.as_str()).collect();

        leave(
            &scene.run,
            at,
            StepStatus::Succeeded,
            "next",
            Some(json!({ "pages": names })),
        )
        .await
    })
    .await
}

/// What the outage is about: its monitor, or its service and those it took down with it. Nothing is said about a
/// service that is muted, whatever dragged it along.
async fn concerned(scene: &Scene) -> laravel::Result<Vec<Uuid>> {
    let Subject::Service(service) = &scene.subject else {
        return Ok(vec![scene.subject.id()]);
    };
    let mut ids = vec![service.id];
    ids.extend(
        Payload::of(&scene.event)
            .service
            .into_iter()
            .flat_map(|service| service.affected)
            .filter(|affected| affected.status == ServiceStatus::Down)
            .map(|affected| affected.id),
    );

    Service::query()
        .filter(Service::id.is_in(ids) & Service::muted_at.is_null())
        .pluck(Service::id)
        .await
}

async fn skip(scene: &Scene, at: &At<'_>, reason: &str) -> laravel::Result<Outcome> {
    leave(
        &scene.run,
        at,
        StepStatus::Skipped,
        "next",
        Some(json!({ "reason": reason })),
    )
    .await
}

async fn leave_muted(scene: &Scene, at: &At<'_>) -> laravel::Result<Outcome> {
    leave(
        &scene.run,
        at,
        StepStatus::Skipped,
        "next",
        Some(json!({ "reason": "muted" })),
    )
    .await
}

async fn follow_up(at: &At<'_>, notify: &NotifyAlerted) -> laravel::Result<Outcome> {
    db::transaction(async |_| {
        let Some(scene) = Scene::open(at, true).await? else {
            return Ok(Outcome::Ended);
        };

        if let Some(recorded) = recorded(&scene.run, &at.node.id).await? {
            return Ok(recorded);
        }

        if scene.is_muted() {
            return leave_muted(&scene, at).await;
        }

        let occurrence = scene.occurrence(at);
        let Some(alert) = occurrence.alert(Purpose::Follow, notify.message.as_ref())? else {
            return leave(
                &scene.run,
                at,
                StepStatus::Skipped,
                "next",
                Some(json!({ "reason": "nothing_to_say" })),
            )
            .await;
        };

        let channels = match scene.run.mode {
            RunMode::Test => effects::would_be_alerted(&scene.run).await?,
            RunMode::Live => effects::alerted_channels(&scene.run).await?,
        };
        let kind = occurrence.delivery_kind(Purpose::Follow);
        let output = effects::send(&scene.run, &at.node.id, kind, &alert, channels).await?;

        leave(&scene.run, at, StepStatus::Succeeded, "next", Some(output)).await
    })
    .await
}

async fn start_reminding(at: &At<'_>, remind: &Remind) -> laravel::Result<Outcome> {
    db::transaction(async |_| {
        let Some(mut scene) = Scene::open(at, false).await? else {
            return Ok(Outcome::Ended);
        };

        let Some(seconds) = interval(remind, &scene).filter(|_| !scene.is_resolved) else {
            return leave(
                &scene.run,
                at,
                StepStatus::Succeeded,
                "done",
                Some(json!({ "times": 0 })),
            )
            .await;
        };

        park(&mut scene.run, at, &at.node.id).await?;

        Ok(Outcome::Parked { seconds })
    })
    .await
}

/// One round of a remind node: sends unless the monitor is being left alone, and says whether another follows.
async fn remind_again(at: &At<'_>, remind: &Remind, round: u32) -> laravel::Result<Outcome> {
    let step = format!("{}#{round}", at.node.id);

    db::transaction(async |_| {
        let Some(mut scene) = Scene::open(at, false).await? else {
            return Ok(Outcome::Ended);
        };

        let is_sent = FlowRunStep::query()
            .filter(FlowRunStep::flow_run_id.eq(scene.run.id) & FlowRunStep::step.eq(step.as_str()))
            .exists()
            .await?;

        let is_spent = !scene.is_resolved && !is_sent && send_reminder(&scene, at, remind, &step).await?;

        // A round that kept quiet for a pause or maintenance is not one of the reminders asked for:
        // an outage that outlasts the window is still reminded about as often as the node says...
        let reminded = reminded(&scene.run, &at.node.id).await?;
        let is_last = remind.max_times.is_some_and(|max| reminded >= max)
            || round >= MAX_REMINDER_ROUNDS
            || is_spent
            || scene.run.mode == RunMode::Test;
        let next = interval(remind, &scene).filter(|_| !scene.is_resolved && !is_last);

        match next {
            Some(seconds) => Ok(Outcome::Parked { seconds }),
            None => {
                unpark(&mut scene.run).await?;

                leave(
                    &scene.run,
                    at,
                    StepStatus::Succeeded,
                    "done",
                    Some(json!({ "times": reminded })),
                )
                .await
            }
        }
    })
    .await
}

/// How many reminders a remind node has sent: its rounds, without the quiet ones and the last word.
async fn reminded(run: &FlowRun, node_id: &str) -> laravel::Result<u32> {
    let rounds = FlowRunStep::query()
        .filter(
            FlowRunStep::flow_run_id.eq(run.id)
                & FlowRunStep::node_id.eq(node_id)
                & FlowRunStep::step.ne(node_id)
                & FlowRunStep::status.eq(StepStatus::Succeeded),
        )
        .pluck(FlowRunStep::output)
        .await?;
    let reminders = rounds
        .iter()
        .filter(|output| output.as_ref().is_none_or(|output| output["final"] != json!(true)))
        .count();

    Ok(u32::try_from(reminders).unwrap_or(u32::MAX))
}

/// Sends one reminder. A run that has sent as many alerts as it may says so instead, once, and
/// returns `true`: every further round would only be held back and summed up, window after window.
async fn send_reminder(scene: &Scene, at: &At<'_>, remind: &Remind, step: &str) -> laravel::Result<bool> {
    let is_live = scene.run.mode == RunMode::Live;
    let is_quiet = is_live && Quiet::of(&scene.subject, at.plan.event).await?.is_some();
    let occurrence = scene.occurrence(at);
    let alert = occurrence.alert(Purpose::Remind, remind.message.as_ref())?;

    let Some(alert) = alert.filter(|_| !is_quiet) else {
        let reason = if scene.is_muted() { "muted" } else { "quiet" };
        let output = json!({ "reason": reason });
        write_step(
            &scene.run,
            &at.node.id,
            step,
            StepStatus::Skipped,
            None,
            Some(output),
            None,
        )
        .await?;

        return Ok(false);
    };

    let channels = effects::channels(&remind.targets, &scene.subject).await?;
    let spent = match (&scene.outage, is_live) {
        (Some(outage), true) => limits::used_up(&scene.run).await?.map(|limit| (outage, limit)),
        _ => None,
    };

    let output = match spent {
        Some((outage, limit)) => {
            let alert = match &scene.subject {
                Subject::Monitor(monitor) => Alert::reminders_stopped(monitor, outage, limit)?,
                Subject::Service(service) => {
                    Alert::service(service, ServiceNews::RemindersStopped { limit }, outage, "")?
                }
            };
            let mut output =
                effects::send(&scene.run, &at.node.id, DeliveryKind::LastReminder, &alert, channels).await?;
            output["final"] = json!(true);

            output
        }
        None => {
            let kind = occurrence.delivery_kind(Purpose::Remind);

            effects::send(&scene.run, &at.node.id, kind, &alert, channels).await?
        }
    };

    write_step(
        &scene.run,
        &at.node.id,
        step,
        StepStatus::Succeeded,
        None,
        Some(output),
        None,
    )
    .await?;

    Ok(spent.is_some())
}

/// Why a monitor or service is being left alone, and until when if that is known.
struct Quiet {
    reason: &'static str,
    until: Option<Timestamp>,
}

impl Quiet {
    /// Alerts used to come from checks, which a paused monitor or one under maintenance does not get.
    async fn of(subject: &Subject, event: EventType) -> laravel::Result<Option<Quiet>> {
        if matches!(subject, Subject::Service(service) if service.muted_at.is_some()) {
            return Ok(Some(Quiet {
                reason: "muted",
                until: None,
            }));
        }

        let ids: Vec<Uuid> = subject.monitors().iter().map(|monitor| monitor.id).collect();
        let maintenance = maintenance::current_for(&ids).await?;
        let ends_at = subject
            .monitors()
            .iter()
            .filter_map(|monitor| maintenance.ends_for(monitor.id))
            .min();

        let is_quiet = match subject {
            Subject::Monitor(monitor) if monitor.paused => {
                return Ok(Some(Quiet {
                    reason: "paused",
                    until: None,
                }));
            }
            Subject::Monitor(_) => ends_at.is_some(),
            Subject::Service(service) => Self::covers(service, &maintenance, event),
        };

        Ok(is_quiet.then_some(match ends_at {
            Some(_) => Quiet {
                reason: "maintenance",
                until: ends_at,
            },
            None => Quiet {
                reason: "paused",
                until: None,
            },
        }))
    }

    /// A service is left alone when it does not work on purpose. One that only lost its margin to a pause or planned
    /// work, with nothing broken, is at risk by choice too, which is nothing to warn about.
    fn covers(service: &Service, maintenance: &Maintenance, event: EventType) -> bool {
        let (_, status) = services::states(service, maintenance);
        let is_broken =
            service.roles.iter().flat_map(|role| role.members.iter()).any(|member| {
                member.monitor.display_status(maintenance.covers(member.monitor_id)) == DisplayStatus::Down
            });

        matches!(status, ServiceStatus::Paused | ServiceStatus::Maintenance)
            || (event == EventType::ServiceAtRisk && !is_broken)
    }

    /// How long to wait before looking again: until the window ends, or a while when nothing says
    /// when a pause does.
    fn seconds(&self) -> u32 {
        let now = laravel::now().timestamp().as_second();

        match self.until {
            Some(until) => u32::try_from(until.as_second() - now)
                .unwrap_or(0)
                .clamp(SHORTEST_POSTPONEMENT, LONGEST_POSTPONEMENT),
            None => PAUSE_POLL,
        }
    }
}

/// How often a postponed alert looks whether its monitor is still paused, or its service still muted: every five minutes.
const PAUSE_POLL: u32 = 5 * 60;
const SHORTEST_POSTPONEMENT: u32 = 30;
const LONGEST_POSTPONEMENT: u32 = 24 * 60 * 60;
/// A postponed alert gives up after this many looks, which is about a week of a paused monitor.
const MAX_POSTPONEMENTS: u32 = 2_000;

/// How long a remind node waits between rounds, or `None` when it follows a monitor that has no reminders set. A
/// service follows the shortest interval among its monitors.
fn interval(remind: &Remind, scene: &Scene) -> Option<u32> {
    remind.interval_seconds.or_else(|| {
        scene
            .subject
            .monitors()
            .iter()
            .filter_map(|monitor| u32::try_from(monitor.reminder_minutes?).ok())
            .min()
            .map(|minutes| minutes * 60)
    })
}

async fn reject(at: &At<'_>, error: String) -> laravel::Result<Outcome> {
    db::transaction(async |_| {
        let Some(mut scene) = Scene::open(at, true).await? else {
            return Ok(Outcome::Ended);
        };

        fail_node(&mut scene, at, &format!("The node cannot be read: {error}")).await
    })
    .await
}

async fn stop_at_limit(at: &At<'_>) -> laravel::Result<Outcome> {
    db::transaction(async |_| {
        let Some(mut scene) = Scene::open(at, true).await? else {
            return Ok(Outcome::Ended);
        };

        let error = format!("The run was stopped after {MAX_STEPS} steps.");
        end(&mut scene.run, RunStatus::Failed, Some("step_limit"), Some(error)).await?;

        Ok(Outcome::Ended)
    })
    .await
}

async fn finish(flow_run_id: Uuid) -> laravel::Result<()> {
    db::transaction(async |_| {
        let run = scope::runs()
            .filter(FlowRun::id.eq(flow_run_id))
            .lock_for_update()
            .first()
            .await?;

        if let Some(mut run) = run.filter(FlowRun::is_live) {
            end(&mut run, RunStatus::Completed, None, None).await?;
        }

        Ok(())
    })
    .await
}

/// Ends a run whose workflow gave up, such as after a step kept failing.
pub async fn fail(flow_run_id: Uuid, error: String) -> laravel::Result<()> {
    db::transaction(async |_| {
        let run = scope::runs()
            .filter(FlowRun::id.eq(flow_run_id))
            .lock_for_update()
            .first()
            .await?;

        if let Some(mut run) = run.filter(FlowRun::is_live) {
            end(&mut run, RunStatus::Failed, None, Some(error)).await?;
        }

        Ok(())
    })
    .await
}

/// A node that could not do its work leaves by `failed` when that leads somewhere; otherwise the run fails.
async fn fail_node(scene: &mut Scene, at: &At<'_>, error: &str) -> laravel::Result<Outcome> {
    let id = &at.node.id;
    let handle = at.plan.graph.is_connected(id, "failed").then_some("failed");

    write_step(&scene.run, id, id, StepStatus::Failed, handle, None, Some(error)).await?;

    match handle {
        Some(handle) => Ok(Outcome::took(handle)),
        None => {
            end(&mut scene.run, RunStatus::Failed, None, Some(error.to_owned())).await?;

            Ok(Outcome::Ended)
        }
    }
}

/// Records how a node was left and hands the walk its handle.
async fn leave(
    run: &FlowRun,
    at: &At<'_>,
    status: StepStatus,
    handle: &str,
    output: Option<Value>,
) -> laravel::Result<Outcome> {
    write_step(run, &at.node.id, &at.node.id, status, Some(handle), output, None).await?;

    Ok(Outcome::took(handle))
}

/// What a sending step left behind when it ran before, so a step retried after a crash does not send twice.
async fn recorded(run: &FlowRun, step: &str) -> laravel::Result<Option<Outcome>> {
    let row = FlowRunStep::query()
        .filter(FlowRunStep::flow_run_id.eq(run.id) & FlowRunStep::step.eq(step))
        .first()
        .await?;

    Ok(row.and_then(|row| row.handle).map(|handle| Outcome::Took { handle }))
}

/// How many seconds a node has held the run since it parked there.
async fn waited(run: &FlowRun, step: &str) -> laravel::Result<i64> {
    let parked = FlowRunStep::query()
        .filter(FlowRunStep::flow_run_id.eq(run.id) & FlowRunStep::step.eq(step))
        .first()
        .await?;

    Ok(parked.map_or(0, |row| {
        (laravel::now().timestamp().as_second() - row.started_at.as_second()).max(0)
    }))
}

async fn park(run: &mut FlowRun, at: &At<'_>, step: &str) -> laravel::Result<()> {
    write_step(run, &at.node.id, step, StepStatus::Waiting, None, None, None).await?;

    update!(run {
        status: RunStatus::Waiting,
        waiting_for: Some(at.node.id.clone()),
    })
    .await?;

    Ok(())
}

async fn unpark(run: &mut FlowRun) -> laravel::Result<()> {
    update!(run {
        status: RunStatus::Running,
        waiting_for: None::<String>,
    })
    .await?;

    Ok(())
}

async fn write_step(
    run: &FlowRun,
    node_id: &str,
    step: &str,
    status: StepStatus,
    handle: Option<&str>,
    output: Option<Value>,
    error: Option<&str>,
) -> laravel::Result<()> {
    let now = laravel::now();
    let finished_at = (status != StepStatus::Waiting).then(|| now.timestamp());
    let existing = FlowRunStep::query()
        .filter(FlowRunStep::flow_run_id.eq(run.id) & FlowRunStep::step.eq(step))
        .first()
        .await?;

    match existing {
        Some(mut row) => {
            update!(row {
                status,
                handle: handle.map(str::to_owned),
                output,
                error: error.map(str::to_owned),
                finished_at,
            })
            .await?;
        }
        None => {
            create!(FlowRunStep {
                flow_run_id: run.id,
                node_id: node_id.to_owned(),
                step: step.to_owned(),
                status,
                handle: handle.map(str::to_owned),
                output,
                error: error.map(str::to_owned),
                started_at: now,
                finished_at,
            })
            .await?;
        }
    }

    Ok(())
}

/// Closes a run. Steps still waiting are marked skipped, and a run that failed before it alerted
/// anyone about a monitor going down tells the admins.
pub async fn end(
    run: &mut FlowRun,
    status: RunStatus,
    reason: Option<&str>,
    error: Option<String>,
) -> laravel::Result<()> {
    let now = laravel::now().timestamp();

    update!(run {
        status,
        reason: reason.map(str::to_owned),
        error: error.clone(),
        waiting_for: None::<String>,
        finished_at: now,
    })
    .await?;

    update!(FlowRunStep::query().filter(
        FlowRunStep::flow_run_id.eq(run.id) & FlowRunStep::status.eq(StepStatus::Waiting)
    ) {
        status: StepStatus::Skipped,
        finished_at: now,
    })
    .await?;

    if status == RunStatus::Failed && run.mode == RunMode::Live {
        if let Some(flow) = Flow::find(run.flow_id).await? {
            logs::record(Event::AutomationRunFailed)
                .by_system()
                .on(&flow)
                .with("error", &error)
                .await?;
        }

        warn_if_silent(run, error.as_deref().unwrap_or("The run failed.")).await?;
    }

    Ok(())
}

async fn warn_if_silent(run: &FlowRun, error: &str) -> laravel::Result<()> {
    let Some(event) = scope::events()
        .filter(RecordedEvent::id.eq(run.event_id))
        .first()
        .await?
    else {
        return Ok(());
    };
    // One that only emails subscribers was never going to alert the team.
    let version = FlowVersion::find(run.flow_version_id).await?;
    if version.is_some_and(|version| !version.graph.alerts_team()) {
        return Ok(());
    }

    if event.kind != EventType::MonitorDown.name() {
        return Ok(());
    }

    // Another flow may have told someone of the same outage, which is as good...
    let about = match run.incident_id {
        Some(incident_id) => AlertDelivery::incident_id.eq(incident_id),
        None => AlertDelivery::flow_run_id.eq(run.id),
    };
    let has_alerted = scope::deliveries()
        .filter(about & AlertDelivery::status.is_in(DeliveryStatus::OUT))
        .exists()
        .await?;

    if !has_alerted {
        notices::nobody_alerted(&event, &format!("the automation that covers it failed. {error}")).await;
    }

    Ok(())
}

/// Tries a flow version on an event right now: nothing is sent, nothing waits, and the trace is kept as a test run.
pub async fn test(
    flow: &Flow,
    version: &FlowVersion,
    event: &RecordedEvent,
    decisions: &HashMap<String, String>,
) -> laravel::Result<FlowRun> {
    let run = create!(FlowRun {
        team_id: flow.team_id,
        flow_id: flow.id,
        flow_version_id: version.id,
        event_id: event.id,
        monitor_id: event.monitor_id,
        service_id: event.service_id(),
        incident_id: event.incident_id,
        dedupe_key: format!("test:{}", laravel::str::uuid7()),
        mode: RunMode::Test,
        started_at: laravel::now(),
    })
    .await?;

    if let Err(error) = Box::pin(self::run(run.id, &Driver::Inline(decisions))).await {
        fail(run.id, error.to_string()).await?;
    }

    FlowRun::find_or_fail(run.id).await
}
