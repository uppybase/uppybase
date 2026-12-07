use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::models::{CheckResult, Incident, Monitor};

const LISTED: u64 = 100;
const TIMELINE_RESULTS: u64 = 300;
/// How far around an incident its timeline reaches, to show the checks leading up to it and the recovery.
const MARGIN_MINUTES: i64 = 10;

#[laravel::query]
pub struct IndexQuery {
    /// Only incidents that are still unresolved.
    #[default]
    open: bool,
    monitor: Option<Uuid>,
    period: Option<Period>,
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
    let incidents = Incident::query()
        .with(Incident::monitor)
        .filter(query.open.then(|| Incident::resolved_at.is_null()))
        .filter(query.monitor.map(|id| Incident::monitor_id.eq(id)))
        .filter(
            query
                .period
                .map(|period| Incident::started_at.ge(laravel::now().minus(period.days().days()).timestamp())),
        )
        .order_by(Incident::started_at.desc())
        .order_by(Incident::id.desc())
        .limit(LISTED)
        .get()
        .await?;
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
        },
    ))
}

pub async fn show(mut incident: Incident) -> laravel::Result<Page> {
    incident.load(Incident::monitor).await?;

    let margin = MARGIN_MINUTES.minutes();
    let until = incident.resolved_at.unwrap_or_else(|| laravel::now().timestamp());
    let results = incident
        .monitor
        .check_results()
        .filter(
            CheckResult::checked_at.ge(incident.started_at.checked_sub(margin)?)
                & CheckResult::checked_at.le(until.checked_add(margin)?),
        )
        .order_by(CheckResult::checked_at.desc())
        .order_by(CheckResult::id.desc())
        .limit(TIMELINE_RESULTS)
        .get()
        .await?;

    Ok(inertia::render(
        "incidents/Show",
        props! {
            incident => summary(&incident),
            results,
        },
    ))
}

fn summary(incident: &Incident) -> Value {
    let monitor: &Monitor = &incident.monitor;

    json!({
        "id": incident.id,
        "cause": incident.cause,
        "started_at": incident.started_at,
        "resolved_at": incident.resolved_at,
        "monitor": {
            "id": monitor.id,
            "name": monitor.name,
            "kind": monitor.probe.kind(),
            "target": monitor.probe.target(),
        },
    })
}
