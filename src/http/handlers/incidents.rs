use laravel::db::Builder;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::actions::services;
use crate::models::{AlertDelivery, ChannelKind, CheckResult, DeliveryKind, DeliveryStatus, Incident, Monitor, User};

/// How many incidents the list starts with, and how many each "show more" adds.
const LISTED: u64 = 100;
/// Beyond this the page gets slow; the export has the rest.
const MOST_LISTED: u64 = 1_000;
const TIMELINE_RESULTS: u64 = 300;
/// How far around an incident its timeline reaches, to show the checks leading up to it and the recovery.
const MARGIN_MINUTES: i64 = 10;
/// A monitor retries at most ten times, so the run of failures that opens an incident is never longer.
const LEADING_FAILURES: u64 = 11;

/// One step in the story of an incident, in the order things happened.
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Step {
    /// A check failed while the monitor still had retries left; the first of them is where the trouble began.
    FailedCheck {
        at: Timestamp,
        message: Option<String>,
        first: bool,
    },
    Down {
        at: Timestamp,
        cause: Option<String>,
    },
    Alert {
        at: Timestamp,
        event: String,
        channel_name: String,
        channel_kind: ChannelKind,
        /// What the alert said: the first alert, a reminder, an escalation, a recovery.
        alert: DeliveryKind,
        status: DeliveryStatus,
        /// Only admins get to read it, as it may quote what the channel answered.
        error: Option<String>,
    },
    Recovered {
        at: Timestamp,
    },
}

impl Step {
    fn at(&self) -> Timestamp {
        match self {
            Step::FailedCheck { at, .. } | Step::Down { at, .. } | Step::Alert { at, .. } | Step::Recovered { at } => {
                *at
            }
        }
    }
}

#[laravel::query]
pub struct IndexQuery {
    /// Only incidents that are still unresolved.
    #[default]
    open: bool,
    monitor: Option<Uuid>,
    period: Option<Period>,
    /// How many to list, once someone asked for more than the first lot.
    shown: Option<u64>,
}

impl IndexQuery {
    /// The incidents these filters leave, newest first.
    pub fn incidents(&self) -> Builder<Incident> {
        Incident::query()
            .with(Incident::monitor)
            .filter(self.open.then(|| Incident::resolved_at.is_null()))
            .filter(self.monitor.map(|id| Incident::monitor_id.eq(id)))
            .filter(
                self.period
                    .map(|period| Incident::started_at.ge(laravel::now().minus(period.days().days()).timestamp())),
            )
            .order_by(Incident::started_at.desc())
            .order_by(Incident::id.desc())
    }

    fn shown(&self) -> u64 {
        self.shown.unwrap_or(LISTED).clamp(LISTED, MOST_LISTED)
    }
}

/// How far back the list reaches; without one it lists every incident still kept.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
pub enum Period {
    #[serde(rename = "7d")]
    Week,
    #[serde(rename = "30d")]
    Month,
    #[serde(rename = "90d")]
    Quarter,
}

impl Period {
    fn days(self) -> i64 {
        match self {
            Period::Week => 7,
            Period::Month => 30,
            Period::Quarter => 90,
        }
    }
}

pub async fn index(Query(query): Query<IndexQuery>) -> laravel::Result<Page> {
    let shown = query.shown();
    let incidents = query.incidents().limit(shown).get().await?;
    let total = query.incidents().count().await?;
    let open_count = Incident::query()
        .filter(Incident::resolved_at.is_null())
        .count()
        .await?;
    let monitors: Vec<Value> = Monitor::query()
        .order_by(Monitor::name.asc())
        .order_by(Monitor::id.asc())
        .get()
        .await?
        .iter()
        .map(|monitor| json!({ "id": monitor.id, "name": monitor.name }))
        .collect();

    let incidents: Vec<Value> = incidents.iter().map(summary).collect();

    Ok(inertia::render(
        "incidents/Index",
        props! {
            incidents,
            open => query.open,
            openCount => open_count,
            monitors,
            monitor => query.monitor,
            period => query.period,
            total,
            more => (total > shown && shown < MOST_LISTED).then(|| shown + LISTED),
        },
    ))
}

pub async fn show(Authenticated(user): Authenticated<User>, mut incident: Incident) -> laravel::Result<Page> {
    incident.load(Incident::monitor).await?;

    let margin = MARGIN_MINUTES.minutes();
    let until = incident.resolved_at.unwrap_or_else(|| laravel::now().timestamp());
    let results = match incident.monitor.as_ref() {
        Some(monitor) => {
            monitor
                .check_results()
                .filter(
                    CheckResult::checked_at.ge(incident.started_at.checked_sub(margin)?)
                        & CheckResult::checked_at.le(until.checked_add(margin)?),
                )
                .order_by(CheckResult::checked_at.desc())
                .order_by(CheckResult::id.desc())
                .limit(TIMELINE_RESULTS)
                .get()
                .await?
        }
        None => Vec::new(),
    };
    let service = match incident.monitor_id {
        Some(id) => services::by_monitor().await?.remove(&id),
        None => None,
    };

    Ok(inertia::render(
        "incidents/Show",
        props! {
            incident => summary(&incident),
            service,
            timeline => timeline(&incident, user.is_admin()).await?,
            results,
        },
    ))
}

async fn timeline(incident: &Incident, with_errors: bool) -> laravel::Result<Vec<Step>> {
    let mut steps: Vec<Step> = leading_failures(incident)
        .await?
        .into_iter()
        .enumerate()
        .map(|(index, result)| Step::FailedCheck {
            at: result.checked_at,
            message: result.message,
            first: index == 0,
        })
        .collect();

    steps.push(Step::Down {
        at: incident.started_at,
        cause: incident.cause.clone(),
    });

    let deliveries = incident
        .alert_deliveries()
        .order_by(AlertDelivery::created_at.asc())
        .order_by(AlertDelivery::id.asc())
        .get()
        .await?;

    steps.extend(deliveries.into_iter().map(|delivery| Step::Alert {
        at: delivery.created_at,
        event: delivery.event,
        channel_name: delivery.channel_name,
        channel_kind: delivery.channel_kind,
        alert: delivery.kind,
        status: delivery.status,
        error: delivery.error.filter(|_| with_errors),
    }));

    if let Some(resolved_at) = incident.resolved_at {
        steps.push(Step::Recovered { at: resolved_at });
    }

    steps.sort_by_key(Step::at);

    Ok(steps)
}

/// The failed checks that used up the retries, oldest first, without the last one: that check is the incident opening.
async fn leading_failures(incident: &Incident) -> laravel::Result<Vec<CheckResult>> {
    let Some(monitor) = incident.monitor.as_ref() else {
        return Ok(Vec::new());
    };
    let before = monitor
        .check_results()
        .filter(CheckResult::checked_at.le(incident.started_at));
    let last_passed_at = before
        .clone()
        .filter(CheckResult::up.eq(true))
        .order_by(CheckResult::checked_at.desc())
        .first()
        .await?
        .map(|result| result.checked_at);

    let mut failures = before
        .filter(CheckResult::up.eq(false))
        .filter(last_passed_at.map(|at| CheckResult::checked_at.gt(at)))
        .order_by(CheckResult::checked_at.desc())
        .order_by(CheckResult::id.desc())
        .limit(LEADING_FAILURES)
        .get()
        .await?;

    if !failures.is_empty() {
        failures.remove(0);
    }
    failures.reverse();

    Ok(failures)
}

fn summary(incident: &Incident) -> Value {
    json!({
        "id": incident.id,
        "cause": incident.cause,
        "started_at": incident.started_at,
        "resolved_at": incident.resolved_at,
        "monitor": incident.monitor.as_ref().map(|monitor| json!({
            "id": monitor.id,
            "name": monitor.name,
            "kind": monitor.probe.kind(),
            "target": monitor.probe.target(),
            "paused": monitor.paused,
        })),
    })
}
