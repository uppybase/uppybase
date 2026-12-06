use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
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
}

pub async fn index(Query(query): Query<IndexQuery>) -> laravel::Result<Page> {
    let incidents = Incident::query()
        .with(Incident::monitor)
        .filter(query.open.then(|| Incident::resolved_at.is_null()))
        .order_by(Incident::started_at.desc())
        .order_by(Incident::id.desc())
        .limit(LISTED)
        .get()
        .await?;
    let open_count = Incident::query()
        .filter(Incident::resolved_at.is_null())
        .count()
        .await?;

    let incidents: Vec<Value> = incidents.iter().map(summary).collect();

    Ok(inertia::render(
        "incidents/Index",
        props! {
            incidents,
            open => query.open,
            openCount => open_count,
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
