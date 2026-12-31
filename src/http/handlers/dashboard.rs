use std::collections::{BTreeMap, HashMap};

use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Serialize;
use serde_json::{Value, json};

use crate::actions::coverage::Coverage;
use crate::actions::engine;
use crate::actions::maintenance::{self, Ahead};
use crate::actions::notification_channels;
use crate::actions::onboarding;
use crate::actions::outages;
use crate::actions::recent_history;
use crate::actions::services::{self, Overview};
use crate::actions::uptime;
use crate::models::{DisplayStatus, Incident, Monitor, ServiceStatus, User};

const DAY_SECONDS: i64 = 24 * 60 * 60;
const MONTH_DAYS: i64 = 30;
/// A large outage can take hundreds of monitors down. Once more are down than this list holds, the page also sums the
/// outage up; the overview lists them all.
const ATTENTION: usize = 10;
const SERVICES: usize = 10;
const RECENT_EVENTS: usize = 10;
const MAINTENANCE_AHEAD: usize = 3;

/// A monitor that is down or slow, with the incident that is open on it, if any.
#[derive(Serialize)]
struct Attention {
    id: Uuid,
    name: String,
    target: Option<String>,
    status: DisplayStatus,
    since: Option<Timestamp>,
    incident: Option<Value>,
}

/// A monitor going down or coming back, from its incidents.
#[derive(Serialize)]
struct Event {
    incident_id: Uuid,
    monitor_id: Uuid,
    monitor: String,
    recovered: bool,
    at: Timestamp,
    cause: Option<String>,
}

/// The filters of the monitor overview, which lived at this address before the dashboard did.
#[laravel::query]
pub struct OverviewFilters {
    tag: Option<String>,
    group: Option<String>,
    environment: Option<String>,
}

impl OverviewFilters {
    /// The overview with the same filters, when a bookmark from before the move carries any.
    fn overview(&self) -> Option<String> {
        let filters: Vec<String> = [
            ("tag", &self.tag),
            ("group", &self.group),
            ("environment", &self.environment),
        ]
        .into_iter()
        .filter_map(|(name, value)| {
            let value = value.as_deref()?;

            Some(format!("{name}={}", utf8_percent_encode(value, NON_ALPHANUMERIC)))
        })
        .collect();

        (!filters.is_empty()).then(|| format!("/monitors?{}", filters.join("&")))
    }
}

#[laravel::auth::page(home)]
pub async fn show(
    Authenticated(user): Authenticated<User>,
    Query(filters): Query<OverviewFilters>,
) -> laravel::Result<Response> {
    if let Some(overview) = filters.overview() {
        return Ok(Redirect::to(overview).into_response());
    }

    let monitors = Monitor::query().order_by(Monitor::name.asc()).get().await?;
    let current = maintenance::current().await?;
    let statuses: Vec<DisplayStatus> = monitors
        .iter()
        .map(|monitor| monitor.display_status(current.covers(monitor.id)))
        .collect();

    let mut counts: BTreeMap<DisplayStatus, usize> = BTreeMap::new();
    for status in &statuses {
        *counts.entry(*status).or_default() += 1;
    }

    let open: HashMap<Uuid, Incident> = Incident::query()
        .filter(Incident::resolved_at.is_null())
        .get()
        .await?
        .into_iter()
        .filter_map(|incident| Some((incident.monitor_id?, incident)))
        .collect();

    let mut alarming: Vec<(&Monitor, &DisplayStatus)> = monitors
        .iter()
        .zip(&statuses)
        .filter(|(_, status)| matches!(status, DisplayStatus::Down | DisplayStatus::Degraded))
        .collect();
    alarming.sort_by_key(|(_, status)| std::cmp::Reverse(**status));

    let attention: Vec<Attention> = alarming
        .into_iter()
        .take(ATTENTION)
        .map(|(monitor, status)| Attention {
            id: monitor.id,
            name: monitor.name.clone(),
            target: monitor.probe.target(),
            status: *status,
            since: monitor.status_changed_at,
            incident: open.get(&monitor.id).map(
                |incident| json!({ "id": incident.id, "cause": incident.cause, "started_at": incident.started_at }),
            ),
        })
        .collect();

    let overview = services::overview(&current).await?;
    let outage = match counts.get(&DisplayStatus::Down) {
        Some(down) if *down > ATTENTION => Some(outages::summary(&monitors, &statuses, &overview, &current).await?),
        _ => None,
    };
    let services = services_needing_attention(&overview);

    let events = recent_events(&monitors).await?;
    let total = monitors.len();

    Ok(inertia::render(
        "dashboard/Show",
        props! {
            engine => engine::health().await?,
            onboarding => onboarding::progress(&user).await?,
            total,
            counts,
            outage,
            attention,
            uptime => inertia::lazy(async move || average_uptime(&monitors).await),
            avgResponseMs => inertia::defer(average_response),
            events,
            maintenance => maintenance_ahead().await?,
            channelsWithoutBackup => channels_without_backup(&user).await?,
            servicesTotal => services.len(),
            services => services.into_iter().take(SERVICES).collect::<Vec<_>>(),
        },
    )
    .into_response())
}

/// Named to admins, who can give them one. A new installation has other things to do first.
async fn channels_without_backup(user: &User) -> laravel::Result<Vec<Value>> {
    if !user.is_admin() || !Monitor::query().exists().await? {
        return Ok(Vec::new());
    }

    Ok(notification_channels::mail_without_a_way_around()
        .await?
        .iter()
        .map(|channel| json!({ "id": channel.id, "name": channel.name }))
        .collect())
}

/// The mean uptime of all monitors over the last day and the last 30, leaving out those without a check in them.
async fn average_uptime(monitors: &[Monitor]) -> laravel::Result<Value> {
    let today = laravel::now().timestamp().as_second().div_euclid(DAY_SECONDS);
    let month_starts_at = (today - MONTH_DAYS + 1) * DAY_SECONDS;

    Ok(json!({
        "day": uptime::average(monitors, recent_history::starts_at()).await?,
        "month": uptime::average(monitors, month_starts_at).await?,
    }))
}

/// The average response time of every passing check in the last day.
async fn average_response() -> laravel::Result<Option<i64>> {
    let history = recent_history::all().await?;

    Ok(uptime::totals(history.values().flatten()).avg_response_ms)
}

async fn recent_events(monitors: &[Monitor]) -> laravel::Result<Vec<Event>> {
    let since = laravel::now().minus(1.day()).timestamp();
    let names: HashMap<Uuid, &str> = monitors
        .iter()
        .map(|monitor| (monitor.id, monitor.name.as_str()))
        .collect();

    let incidents = Incident::query()
        .filter(Incident::started_at.ge(since) | Incident::resolved_at.ge(since))
        .get()
        .await?;

    let mut events: Vec<Event> = Vec::new();

    for incident in &incidents {
        let Some((monitor_id, name)) = incident.monitor_id.and_then(|id| Some((id, names.get(&id)?))) else {
            continue;
        };
        let event = |recovered: bool, at: Timestamp| Event {
            incident_id: incident.id,
            monitor_id,
            monitor: name.to_string(),
            recovered,
            at,
            cause: incident.cause.clone(),
        };

        if incident.started_at >= since {
            events.push(event(false, incident.started_at));
        }

        if let Some(resolved_at) = incident.resolved_at.filter(|resolved_at| *resolved_at >= since) {
            events.push(event(true, resolved_at));
        }
    }

    events.sort_by_key(|event| std::cmp::Reverse(event.at));
    events.truncate(RECENT_EVENTS);

    Ok(events)
}

async fn maintenance_ahead() -> laravel::Result<Vec<Value>> {
    let now = laravel::now().timestamp();

    Ok(maintenance::ahead(None)
        .await?
        .into_iter()
        .take(MAINTENANCE_AHEAD)
        .map(|Ahead { window, next, coverage }| {
            let monitors = match coverage {
                Coverage::All => 0,
                Coverage::Only(ids) => ids.len(),
            };

            json!({
                "id": window.id,
                "title": window.title,
                "starts_at": next.starts_at,
                "ends_at": next.ends_at,
                "active": next.starts_at <= now,
                "all_monitors": window.all_monitors,
                "monitors": monitors,
            })
        })
        .collect())
}

/// The services that are not simply up, most alarming first. A paused or unchecked service asks for nothing.
fn services_needing_attention(overview: &Overview) -> Vec<Value> {
    let mut services: Vec<(ServiceStatus, Value)> = overview
        .services
        .iter()
        .map(|service| (service, overview.reading(service.id).status))
        .filter(|(_, status)| *status > ServiceStatus::Paused)
        .map(|(service, status)| {
            (
                status,
                json!({
                    "id": service.id,
                    "name": service.name,
                    "status": status,
                    "cause": overview.cause(service.id),
                }),
            )
        })
        .collect();
    services.sort_by_key(|(status, _)| std::cmp::Reverse(*status));

    services.into_iter().map(|(_, service)| service).collect()
}
