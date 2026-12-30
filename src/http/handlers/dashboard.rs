use std::collections::{BTreeMap, HashMap};

use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Serialize;
use serde_json::{Value, json};

use crate::actions::engine;
use crate::actions::maintenance::{self, Maintenance};
use crate::actions::notification_channels;
use crate::actions::onboarding;
use crate::actions::services;
use crate::actions::uptime::{self, Bucket};
use crate::models::{DisplayStatus, Incident, Monitor, ServiceStatus, User};

const DAY_BUCKET_SECONDS: i64 = 30 * 60;
const DAY_BUCKETS: i64 = 48;
const MONTH_DAYS: i64 = 30;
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
    let ids: Vec<Uuid> = monitors.iter().map(|monitor| monitor.id).collect();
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

    let attention: Vec<Attention> = monitors
        .iter()
        .zip(&statuses)
        .filter(|(_, status)| matches!(status, DisplayStatus::Down | DisplayStatus::Degraded))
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

    let day = uptime::history(&ids, DAY_BUCKET_SECONDS, DAY_BUCKETS).await?;
    let month = uptime::daily_history(&ids, MONTH_DAYS).await?;
    let all_day: Vec<Bucket> = day.values().flatten().cloned().collect();

    Ok(inertia::render(
        "dashboard/Show",
        props! {
            engine => engine::health().await?,
            onboarding => onboarding::progress(&user).await?,
            total => monitors.len(),
            counts,
            attention,
            uptime => json!({
                "day": average_uptime(&monitors, &day).await?,
                "month": average_uptime(&monitors, &month).await?,
            }),
            avgResponseMs => uptime::totals(&all_day).avg_response_ms,
            events => recent_events(&monitors).await?,
            maintenance => maintenance_ahead().await?,
            channelsWithoutBackup => channels_without_backup(&user).await?,
            services => services_needing_attention(&current).await?,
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

/// The mean of every monitor's uptime over its buckets, leaving out monitors without checks there.
async fn average_uptime(monitors: &[Monitor], history: &HashMap<Uuid, Vec<Bucket>>) -> laravel::Result<Option<f64>> {
    let ids: Vec<Uuid> = monitors.iter().map(|monitor| monitor.id).collect();
    let downtime = uptime::downtime(&ids, uptime::starts_at(history)).await?;

    let shares: Vec<f64> = monitors
        .iter()
        .filter_map(|monitor| {
            let buckets = history.get(&monitor.id)?;

            uptime::share(monitor, buckets, downtime.get(&monitor.id).copied().unwrap_or(0))
        })
        .collect();

    Ok((!shares.is_empty()).then(|| shares.iter().sum::<f64>() / shares.len() as f64))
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

    Ok(maintenance::ahead()
        .await?
        .into_iter()
        .take(MAINTENANCE_AHEAD)
        .map(|(window, next)| {
            json!({
                "id": window.id,
                "title": window.title,
                "starts_at": next.starts_at,
                "ends_at": next.ends_at,
                "active": next.starts_at <= now,
                "all_monitors": window.all_monitors,
                "monitors": window.monitors.len(),
            })
        })
        .collect())
}

/// The services that are not simply up, most alarming first. A paused or unchecked service asks for nothing.
async fn services_needing_attention(maintenance: &Maintenance) -> laravel::Result<Vec<Value>> {
    let overview = services::overview(maintenance).await?;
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

    Ok(services.into_iter().map(|(_, service)| service).collect())
}
